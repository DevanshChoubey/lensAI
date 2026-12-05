//! Secret sync on `Api` (Wave 11, External Secrets): the list and trace as a snapshot ticket,
//! the "Synced by" mark of a Secret, force sync through the generic gated merge patch, and
//! create from template through its own dry run and confirmation (rules A1, A4, A5, D7).

use super::reads::stamp_snapshot;
use super::several::read_each;
use super::{Api, Ticket};
use crate::actions::Confirmation;
use crate::esync::{EsyncCreatePlan, kind_refusal};
use crate::merge_patch::{MergePatchPlan, MergePatchRequest};
use kubecortex_core::esync::{
    EsoKind, EsyncState, EsyncView, ExternalSecretForm, ForceSync, ForceSyncRefused, SyncedBy,
};
use kubecortex_core::{
    ActionOutcome, ActionRisk, ContextId, GatedPatchTarget, NamespaceScope, QueryError,
    QueryErrorKind, QueryResult, ReadScope, Target,
};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

fn error_for(context: &ContextId, namespace: &str, name: &str, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: Target {
            context: context.clone(),
            namespace: Some(namespace.to_owned()),
            kind: EsoKind::ExternalSecret.kind_name().to_owned(),
            name: Some(name.to_owned()),
        },
        message,
    }
}

impl Api {
    /// Reads the External Secrets of `scope`: stores, `ExternalSecrets` with their state, stale
    /// refresh and attention, judged at this ticket's clock. A snapshot taken when the read
    /// finished. Not installed, not readable and an unsupported version are states of
    /// [`EsyncState`], never an empty list.
    pub fn esync(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> Ticket<QueryResult<EsyncState>> {
        let span = tracing::info_span!("esync", context = %context, scope = ?scope);
        let read = read_each(scope, |read| self.backend.esync_read(context, read));
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let judged = match read.await {
                QueryResult::Value(snapshot) => QueryResult::Value(kubecortex_core::Snapshot {
                    value: EsyncState::build(snapshot.value, clock.now()),
                    freshness: snapshot.freshness,
                    scope: snapshot.scope,
                }),
                QueryResult::Unsupported { reason } => QueryResult::Unsupported { reason },
                QueryResult::Error(error) => QueryResult::Error(error),
            };
            stamp_snapshot(judged, clock.as_ref())
        })
    }

    /// The "Synced by" mark of the Secret `namespace/name`: reads the `ExternalSecrets` of that
    /// namespace and the Secret's owner references (metadata only, never its data).
    pub fn secret_synced_by(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<SyncedBy>> {
        let span =
            tracing::info_span!("secret_synced_by", context = %context, namespace = %namespace);
        let read = self
            .backend
            .esync_read(context, ReadScope::One(namespace.to_owned()));
        let clock = Arc::clone(&self.clock);
        let (namespace, name) = (namespace.to_owned(), name.to_owned());
        self.spawn_ticket(span, async move {
            let judged = match read.await {
                QueryResult::Value(snapshot) => {
                    let value = match EsyncState::build(snapshot.value, clock.now()) {
                        EsyncState::Installed(view) => view.synced_by(&namespace, &name),
                        // No controller is there to write it.
                        EsyncState::NotInstalled { .. } => SyncedBy::NotSynced,
                        EsyncState::NotReadable { reason } => SyncedBy::Unknown { reason },
                        EsyncState::UnsupportedVersion { served, known } => SyncedBy::Unknown {
                            reason: format!(
                                "External Secrets serves {} and the app reads {}",
                                served.join(", "),
                                known.join(", ")
                            ),
                        },
                    };
                    QueryResult::Value(kubecortex_core::Snapshot {
                        value,
                        freshness: snapshot.freshness,
                        scope: snapshot.scope,
                    })
                }
                QueryResult::Unsupported { reason } => QueryResult::Unsupported { reason },
                QueryResult::Error(error) => QueryResult::Error(error),
            };
            stamp_snapshot(judged, clock.as_ref())
        })
    }

    /// The force sync of the `ExternalSecret` `namespace/name` of `view`, stamped with this
    /// `Api`'s clock (the documented `force-sync=$(date +%s)`). Changes nothing.
    ///
    /// # Errors
    /// [`ForceSyncRefused::NotFound`] when the view has no such `ExternalSecret`.
    pub fn force_sync_of(
        &self,
        view: &EsyncView,
        namespace: &str,
        name: &str,
    ) -> Result<ForceSync, ForceSyncRefused> {
        let seconds = self
            .clock
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        view.force_sync(namespace, name, seconds)
    }

    /// Dry-runs `force` (the merge patch bound to the version the user was shown) and returns
    /// the plan to confirm with [`Api::confirm_merge_patch`]. Risk is write, and the plan says
    /// the effect depends on the controller.
    pub fn prepare_force_sync(
        &self,
        context: &ContextId,
        force: &ForceSync,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let target = GatedPatchTarget {
            context: context.clone(),
            group: kubecortex_core::esync::GROUP.to_owned(),
            version: force.version.name().to_owned(),
            kind: EsoKind::ExternalSecret.kind_name().to_owned(),
            plural: EsoKind::ExternalSecret.plural().to_owned(),
            namespace: Some(force.namespace.clone()),
            name: force.name.clone(),
        };
        let request = MergePatchRequest {
            target,
            resource_version: force.resource_version.clone(),
            patch: force.patch.clone(),
            verb: "Force refresh".to_owned(),
            risk: ActionRisk::Write,
            effect: force.effect.clone(),
            controller_dependent: true,
        };
        self.prepare_patch_as(
            request,
            kubecortex_core::PatchSubresource::Main,
            crate::production::ChangeKind::ExternalSecretForceSync,
        )
    }

    /// Checks the form, writes its manifest and asks the server for a dry run of creating it.
    /// Changes nothing. A form with problems is an `Err` naming the first; the screen shows
    /// them all from [`ExternalSecretForm::problems`] before calling this.
    pub fn prepare_esync_create(
        &self,
        context: &ContextId,
        form: &ExternalSecretForm,
    ) -> Ticket<Result<EsyncCreatePlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare_esync_create", context = %context, namespace = %form.namespace, name = %form.name
        );
        let target = form.target(context.clone());
        let epoch = self.gate.epoch(context);
        let needs_typed_name = self.gate.is_protected(context);
        let kind = crate::production::ChangeKind::ExternalSecretCreate;
        if let Some(reason) = crate::production::refusal(needs_typed_name, context, kind) {
            let error = error_for(&target.context, &target.namespace, &target.name, reason);
            let error = crate::production::refusal_error(error.target, error.message);
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let backend = Arc::clone(&self.backend);
        let built = form.to_value().and_then(|v| form.to_yaml().map(|y| (v, y)));
        self.spawn_ticket(span, async move {
            let (body, yaml) = built.map_err(|problems| {
                error_for(
                    &target.context,
                    &target.namespace,
                    &target.name,
                    format!("the form is not complete: {problems:?}"),
                )
            })?;
            if let Some(why) = kind_refusal(&target, &body) {
                return Err(error_for(
                    &target.context,
                    &target.namespace,
                    &target.name,
                    why,
                ));
            }
            let dry_run = backend.esync_create_dry_run(&target, &body).await?;
            Ok(EsyncCreatePlan::new(
                target,
                body,
                yaml,
                dry_run,
                epoch,
                needs_typed_name,
            ))
        })
    }

    /// Creates the `ExternalSecret` if the gate lets the plan through; otherwise
    /// [`ActionOutcome::Cancelled`] and the cluster is not touched.
    pub fn confirm_esync_create(
        &self,
        plan: EsyncCreatePlan,
        confirmation: Confirmation,
    ) -> Ticket<ActionOutcome> {
        let span = tracing::info_span!(
            "confirm_esync_create",
            context = %plan.target().context,
            namespace = %plan.target().namespace,
            name = %plan.target().name,
        );
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "esync create refused");
                return ActionOutcome::Cancelled { reason };
            }
            backend.esync_create(plan.target(), plan.body()).await
        })
    }
}
