//! `Api::prepare_merge_patch` and `Api::confirm_merge_patch`: the generic gated patch (Wave 10),
//! sharing the confirmation gate of every other action (rules A4, A5).

use super::several::namespaces_of;
use super::{Api, Ticket};
use crate::actions::Confirmation;
use crate::merge_patch::{MergePatchPlan, MergePatchRequest, target_of_patch};
use crate::production::ChangeKind;
use kubecortex_core::{ActionOutcome, PatchSubresource, QueryError, QueryErrorKind};
use std::sync::Arc;

impl Api {
    /// Asks the server for a dry run of `request.patch` on `request.target`, bound to
    /// `request.resource_version`, and returns the plan to show. Changes nothing on the cluster.
    /// A stale version shows up as [`kubecortex_core::DryRun::Rejected`] in the plan, which
    /// `confirm_merge_patch` then refuses. The plan is bound to the context's current epoch.
    pub fn prepare_merge_patch(
        &self,
        request: MergePatchRequest,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        self.prepare_patch_as(request, PatchSubresource::Main, ChangeKind::MergePatch)
    }

    /// Like [`Api::prepare_merge_patch`] for a patch of the object's `status` subresource.
    pub fn prepare_status_patch(
        &self,
        request: MergePatchRequest,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        self.prepare_patch_as(request, PatchSubresource::Status, ChangeKind::StatusPatch)
    }

    /// A gated patch that A11 knows as `kind` (a replica pin, a force sync): the same dry run
    /// and plan, refused on a production context before any call when A11 refuses the kind.
    pub(super) fn prepare_patch_as(
        &self,
        request: MergePatchRequest,
        subresource: PatchSubresource,
        kind: ChangeKind,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare_merge_patch",
            context = %request.target.context,
            kind = %request.target.kind,
            namespace = ?request.target.namespace,
            name = %request.target.name,
        );
        let plan = self.plan_future(request, subresource, kind);
        self.spawn_ticket(span, plan)
    }

    /// The future behind `prepare_merge_patch` and `prepare_status_patch`.
    #[expect(
        clippy::result_large_err,
        reason = "QueryError is the backend trait's error type; the plan future returns it as is"
    )]
    fn plan_future(
        &self,
        request: MergePatchRequest,
        subresource: PatchSubresource,
        kind: ChangeKind,
    ) -> impl std::future::Future<Output = Result<MergePatchPlan, QueryError>> + Send + 'static
    {
        let epoch = self.gate.epoch(&request.target.context);
        let needs_typed_name = self.gate.is_protected(&request.target.context);
        plan_with(
            Arc::clone(&self.backend),
            request,
            subresource,
            epoch,
            needs_typed_name,
            kind,
        )
    }

    /// Runs a prepared patch if the gate lets it through; otherwise
    /// [`ActionOutcome::Cancelled`] and the cluster is not touched. The backend sends the patch
    /// with the plan's version, and a moved object is [`ActionOutcome::Conflict`], never retried
    /// (rule A5).
    pub fn confirm_merge_patch(
        &self,
        plan: MergePatchPlan,
        confirmation: Confirmation,
    ) -> Ticket<ActionOutcome> {
        let span = tracing::info_span!(
            "confirm_merge_patch",
            context = %plan.target().context,
            kind = %plan.target().kind,
            namespace = ?plan.target().namespace,
            name = %plan.target().name,
        );
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "merge patch refused");
                return ActionOutcome::Cancelled { reason };
            }
            let subresource = plan.subresource();
            let (target, version, patch) = plan.into_parts();
            match subresource {
                PatchSubresource::Main => {
                    backend.gated_merge_patch(&target, &version, &patch).await
                }
                PatchSubresource::Status => {
                    backend.gated_status_patch(&target, &version, &patch).await
                }
            }
        })
    }

    /// Whether each operator family is installed and readable on `context`. A snapshot taken
    /// when the read finished.
    pub fn operator_presence(
        &self,
        context: &kubecortex_core::ContextId,
    ) -> Ticket<kubecortex_core::QueryResult<Vec<kubecortex_core::OperatorStatus>>> {
        let span = tracing::info_span!("operator_presence", context = %context);
        let read = self.backend.operator_presence(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(read.await, clock.as_ref())
        })
    }

    /// Starts the generic watch over the instances of one custom kind. Dropping the
    /// [`super::Watch`] stops it.
    pub fn watch_objects(
        &self,
        context: &kubecortex_core::ContextId,
        crd: kubecortex_core::CrdKind,
        scope: kubecortex_core::NamespaceScope,
    ) -> super::Watch<kubecortex_core::CustomObject> {
        let scope = namespaces_of(crd.namespaced, scope);
        let span = tracing::info_span!(
            "watch_objects", kind = %crd.kind, group = %crd.group, context = %context, scope = ?scope
        );
        self.watch_scope(scope, &span, move |read, sink| {
            self.backend
                .watch_objects(context.clone(), crd.clone(), read, sink)
        })
    }
}

/// Dry-runs `request` on `subresource` and builds the plan bound to `epoch`. A request with no
/// resource version is refused: it would be unconditional (rule A5). On a production context
/// (`needs_typed_name`, read at prepare) a `kind` A11 refuses is `Unsupported` before the dry
/// run.
#[expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; the plan future returns it as is"
)]
pub(super) async fn plan_with(
    backend: Arc<dyn crate::backend::ClusterBackend>,
    request: MergePatchRequest,
    subresource: PatchSubresource,
    epoch: u64,
    needs_typed_name: bool,
    kind: ChangeKind,
) -> Result<MergePatchPlan, QueryError> {
    let context = &request.target.context;
    if let Some(reason) = crate::production::refusal(needs_typed_name, context, kind) {
        return Err(crate::production::refusal_error(
            target_of_patch(&request.target),
            reason,
        ));
    }
    if request.resource_version.is_empty() {
        return Err(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of_patch(&request.target),
            message: "no resource version was given, so the change cannot be bound to the \
                      object that was shown"
                .to_owned(),
        });
    }
    let dry_run = match subresource {
        PatchSubresource::Main => {
            backend
                .prepare_merge_patch(&request.target, &request.resource_version, &request.patch)
                .await?
        }
        PatchSubresource::Status => {
            backend
                .prepare_status_patch(&request.target, &request.resource_version, &request.patch)
                .await?
        }
    };
    Ok(MergePatchPlan::new(request, dry_run, epoch, needs_typed_name, kind).on(subresource))
}
