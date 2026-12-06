//! Delivery actions (Wave 10): refresh and sync an Argo CD application, reconcile, suspend and
//! resume a Flux object, pause, promote, abort and retry a Rollout. Each `prepare_*` reads the
//! object first, lets `kubecortex_core::delivery` build the patch from what it shows (or refuse),
//! dry-runs it bound to the resource version it read, and returns a [`DeliveryPlan`] to confirm
//! with [`Api::confirm_delivery`]. A write never claims the controller's effect (rule A4).

use super::delivery::{application_crd, flux_crd, rollout_crd};
use super::{Api, Ticket};
use crate::actions::Confirmation;
use crate::merge_patch::{MergePatchPlan, MergePatchRequest};
use crate::production::ChangeKind;
use kubecortex_core::{
    ActionOutcome, ActionRisk, ArgoAppDetail, ContextId, CrdKind, CustomObject, DeliveryWarning,
    FluxDetail, FluxResourceKind, GatedPatchTarget, PatchSubresource, QueryError, QueryResult,
    RefreshKind, Refusal, RolloutAction, RolloutRow, SyncOptions, WarningKind, reconcile_patch,
    refresh_patch, resume_patch, rollout_patch, suspend_patch, sync_effect, sync_patch,
    sync_warnings,
};
use serde_json::Value;
use std::sync::Arc;

/// A prepared delivery action: the dry-run plan and the warnings its confirmation carries.
#[derive(Debug)]
pub struct DeliveryPlan {
    /// The plan to confirm.
    pub plan: MergePatchPlan,
    /// Warnings to show with it, in order.
    pub warnings: Vec<DeliveryWarning>,
}

/// Why an action could not be prepared.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DeliveryPrepareError {
    /// The object's own state rules the action out; nothing was sent.
    #[error("{0}")]
    Refused(Refusal),
    /// The object could not be read, so there is nothing to bind the action to.
    #[error("the object could not be read: {0}")]
    NotRead(String),
    /// Reading or dry-running failed.
    #[error("{}", .0.message)]
    Failed(QueryError),
}

/// What an action patch is: the body, the verb on the button and the sentence under it.
pub(super) struct Built {
    pub(super) patch: Value,
    pub(super) subresource: PatchSubresource,
    pub(super) verb: String,
    pub(super) risk: ActionRisk,
    pub(super) effect: String,
    pub(super) warnings: Vec<DeliveryWarning>,
}

fn target_of(context: &ContextId, crd: &CrdKind, object: &CustomObject) -> GatedPatchTarget {
    GatedPatchTarget {
        context: context.clone(),
        group: crd.group.clone(),
        version: crd.version.clone(),
        kind: crd.kind.clone(),
        plural: crd.plural.clone(),
        namespace: object.namespace.clone(),
        name: object.name.clone(),
    }
}

fn requested_at(now: std::time::SystemTime) -> Result<String, Refusal> {
    let stamp = jiff::Timestamp::try_from(now)
        .and_then(|t| jiff::Timestamp::from_second(t.as_second()))
        .map_err(|_| Refusal::new("the clock's time cannot be written as a timestamp"))?;
    Ok(stamp.to_string())
}

impl Api {
    /// Reads the object, builds the patch from it and dry-runs it, all in one ticket.
    pub(super) fn prepare_delivery(
        &self,
        context: &ContextId,
        crd: CrdKind,
        namespace: &str,
        name: &str,
        change: ChangeKind,
        make: impl FnOnce(&CustomObject) -> Result<Built, Refusal> + Send + 'static,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        let span = tracing::info_span!("prepare_delivery", context = %context, kind = %crd.kind, name = %name);
        // A11: refused on production before the object is even read.
        if let Some(reason) =
            crate::production::refusal(self.gate.is_protected(context), context, change)
        {
            let target = kubecortex_core::Target {
                context: context.clone(),
                namespace: Some(namespace.to_owned()),
                kind: crd.kind.clone(),
                name: Some(name.to_owned()),
            };
            let error = crate::production::refusal_error(target, reason);
            return self.spawn_ticket(
                span,
                async move { Err(DeliveryPrepareError::Failed(error)) },
            );
        }
        let read = self
            .backend
            .get_custom_object(context, &crd, Some(namespace), name);
        let context = context.clone();
        let planner = self.clone_for_plan();
        self.spawn_ticket(span, async move {
            let object = match read.await {
                QueryResult::Value(s) => s.value,
                QueryResult::Unsupported { reason } => {
                    return Err(DeliveryPrepareError::NotRead(reason));
                }
                QueryResult::Error(e) => return Err(DeliveryPrepareError::Failed(e)),
            };
            let built = make(&object).map_err(DeliveryPrepareError::Refused)?;
            let request = MergePatchRequest {
                target: target_of(&context, &crd, &object),
                resource_version: object.resource_version.clone(),
                patch: built.patch,
                verb: built.verb,
                risk: built.risk,
                effect: built.effect,
                controller_dependent: true,
            };
            let plan = planner(request, built.subresource, change)
                .await
                .map_err(DeliveryPrepareError::Failed)?;
            Ok(DeliveryPlan {
                plan,
                warnings: built.warnings,
            })
        })
    }

    /// Asks Argo CD to refresh an application (annotation `argocd.argoproj.io/refresh`).
    pub fn prepare_argo_refresh(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
        kind: RefreshKind,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoRefresh,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                let verb = match kind {
                    RefreshKind::Normal => "Refresh",
                    RefreshKind::Hard => "Hard refresh",
                };
                Ok(Built {
                    patch: refresh_patch(&detail, kind)?,
                    subresource: PatchSubresource::Main,
                    verb: verb.to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!(
                        "Asks Argo CD to re-read {} from its source.",
                        detail.row.name
                    ),
                    warnings: Vec::new(),
                })
            },
        )
    }

    /// Asks Argo CD to sync an application (a patch of `operation.sync`). Prune is a
    /// destructive request and is confirmed as one.
    pub fn prepare_argo_sync(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
        options: SyncOptions,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoSync,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                Ok(Built {
                    patch: sync_patch(&detail, options)?,
                    subresource: PatchSubresource::Main,
                    verb: "Sync".to_owned(),
                    risk: if options.is_destructive() {
                        ActionRisk::Destructive
                    } else {
                        ActionRisk::Write
                    },
                    effect: sync_effect(&detail, options),
                    warnings: sync_warnings(&detail, options),
                })
            },
        )
    }

    /// Prepares a sync for each of `apps` (`namespace`, `name`), one dry run each, so the dialog
    /// can show a table and each row is confirmed on its own version.
    pub fn prepare_argo_sync_many(
        &self,
        context: &ContextId,
        apps: &[(String, String)],
        options: SyncOptions,
    ) -> Vec<(String, Ticket<Result<DeliveryPlan, DeliveryPrepareError>>)> {
        apps.iter()
            .map(|(ns, name)| {
                (
                    name.clone(),
                    self.prepare_argo_sync(context, ns, name, options),
                )
            })
            .collect()
    }

    /// Asks a Flux controller to reconcile now (annotation `reconcile.fluxcd.io/requestedAt`).
    pub fn prepare_flux_reconcile(
        &self,
        context: &ContextId,
        kind: FluxResourceKind,
        namespace: &str,
        name: &str,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        let stamp = requested_at(self.clock.now());
        self.prepare_delivery(
            context,
            flux_crd(kind),
            namespace,
            name,
            ChangeKind::FluxReconcile,
            move |o| {
                let detail = FluxDetail::from_object(kind, o);
                Ok(Built {
                    patch: reconcile_patch(&detail, &stamp?)?,
                    subresource: PatchSubresource::Main,
                    verb: "Reconcile".to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!(
                        "Asks the Flux controller to reconcile {} now.",
                        detail.row.name
                    ),
                    warnings: Vec::new(),
                })
            },
        )
    }

    /// Sets `spec.suspend` on a Flux object: its controller then ignores it.
    pub fn prepare_flux_suspend(
        &self,
        context: &ContextId,
        kind: FluxResourceKind,
        namespace: &str,
        name: &str,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        self.prepare_delivery(
            context,
            flux_crd(kind),
            namespace,
            name,
            ChangeKind::FluxSuspend,
            move |o| {
                let detail = FluxDetail::from_object(kind, o);
                Ok(Built {
                    patch: suspend_patch(&detail)?,
                    subresource: PatchSubresource::Main,
                    verb: "Suspend".to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!(
                        "Sets spec.suspend on {}: Flux stops reconciling it until it is resumed.",
                        detail.row.name
                    ),
                    warnings: vec![DeliveryWarning {
                        kind: WarningKind::Suspended,
                        title: "Changes stop being applied".to_owned(),
                        lines: vec![
                            "While suspended, Git changes are not applied to the cluster."
                                .to_owned(),
                        ],
                    }],
                })
            },
        )
    }

    /// Clears `spec.suspend` on a Flux object.
    pub fn prepare_flux_resume(
        &self,
        context: &ContextId,
        kind: FluxResourceKind,
        namespace: &str,
        name: &str,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        self.prepare_delivery(
            context,
            flux_crd(kind),
            namespace,
            name,
            ChangeKind::FluxResume,
            move |o| {
                let detail = FluxDetail::from_object(kind, o);
                Ok(Built {
                    patch: resume_patch(&detail)?,
                    subresource: PatchSubresource::Main,
                    verb: "Resume".to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!("Clears spec.suspend on {}.", detail.row.name),
                    warnings: Vec::new(),
                })
            },
        )
    }

    /// One Rollout action: one patch, to the subresource the action needs.
    pub fn prepare_rollout(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
        action: RolloutAction,
    ) -> Ticket<Result<DeliveryPlan, DeliveryPrepareError>> {
        let kind = ChangeKind::of_rollout(action);
        self.prepare_delivery(context, rollout_crd(), namespace, name, kind, move |o| {
            let row = RolloutRow::from_object(o);
            let risk = match action {
                RolloutAction::Promote | RolloutAction::PromoteFull | RolloutAction::Abort => {
                    ActionRisk::Destructive
                }
                RolloutAction::Pause | RolloutAction::Resume | RolloutAction::Retry => {
                    ActionRisk::Write
                }
            };
            Ok(Built {
                patch: rollout_patch(&row, action)?,
                subresource: action.subresource(),
                verb: action.label().to_owned(),
                risk,
                effect: format!(
                    "{} {}: patches {}.",
                    action.label(),
                    row.name,
                    action.subresource().label()
                ),
                warnings: action.warnings(&row),
            })
        })
    }

    /// Runs a prepared delivery action if the gate lets it through (see
    /// [`Api::confirm_merge_patch`]).
    pub fn confirm_delivery(
        &self,
        plan: DeliveryPlan,
        confirmation: Confirmation,
    ) -> Ticket<ActionOutcome> {
        self.confirm_merge_patch(plan.plan, confirmation)
    }
}

/// A merge patch plan being made, owned by the caller.
type PlanFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<MergePatchPlan, QueryError>> + Send>>;

impl Api {
    /// A handle that plans a patch without borrowing `self`.
    fn clone_for_plan(
        &self,
    ) -> impl Fn(MergePatchRequest, PatchSubresource, ChangeKind) -> PlanFuture + Send + 'static
    {
        let backend = Arc::clone(&self.backend);
        let gate = Arc::clone(&self.gate);
        move |request, subresource, kind| {
            let epoch = gate.epoch(&request.target.context);
            let needs_typed_name = gate.is_protected(&request.target.context);
            let backend = Arc::clone(&backend);
            Box::pin(super::merge_patch::plan_with(
                backend,
                request,
                subresource,
                epoch,
                needs_typed_name,
                kind,
            ))
        }
    }
}
