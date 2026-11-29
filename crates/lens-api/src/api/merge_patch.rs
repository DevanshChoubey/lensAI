//! `Api::prepare_merge_patch` and `Api::confirm_merge_patch`: the generic gated patch (Wave 10),
//! sharing the confirmation gate of every other action (rules A4, A5).

use super::{Api, Ticket};
use crate::actions::Confirmation;
use crate::merge_patch::{MergePatchPlan, MergePatchRequest, target_of_patch};
use lens_core::{ActionOutcome, PatchSubresource, QueryError, QueryErrorKind};
use std::sync::Arc;

impl Api {
    /// Asks the server for a dry run of `request.patch` on `request.target`, bound to
    /// `request.resource_version`, and returns the plan to show. Changes nothing on the cluster.
    /// A stale version shows up as [`lens_core::DryRun::Rejected`] in the plan, which
    /// `confirm_merge_patch` then refuses. The plan is bound to the context's current epoch.
    pub fn prepare_merge_patch(
        &self,
        request: MergePatchRequest,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        self.prepare_patch_on(request, PatchSubresource::Main)
    }

    /// Like [`Api::prepare_merge_patch`] for a patch of the object's `status` subresource.
    pub fn prepare_status_patch(
        &self,
        request: MergePatchRequest,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        self.prepare_patch_on(request, PatchSubresource::Status)
    }

    fn prepare_patch_on(
        &self,
        request: MergePatchRequest,
        subresource: PatchSubresource,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare_merge_patch",
            context = %request.target.context,
            kind = %request.target.kind,
            namespace = ?request.target.namespace,
            name = %request.target.name,
        );
        let plan = self.plan_future(request, subresource);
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
        context: &lens_core::ContextId,
    ) -> Ticket<lens_core::QueryResult<Vec<lens_core::OperatorStatus>>> {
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
        context: &lens_core::ContextId,
        crd: lens_core::CrdKind,
        scope: lens_core::NamespaceScope,
    ) -> super::Watch<lens_core::CustomObject> {
        let slot = crate::backend::Slot::new();
        let sink = self.sink(&slot);
        let span = tracing::info_span!(
            "watch_objects", kind = %crd.kind, group = %crd.group, context = %context, scope = ?scope
        );
        let fut = self
            .backend
            .watch_objects(context.clone(), crd, scope, sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }
}

/// Dry-runs `request` on `subresource` and builds the plan bound to `epoch`. A request with no
/// resource version is refused: it would be unconditional (rule A5).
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
) -> Result<MergePatchPlan, QueryError> {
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
    Ok(MergePatchPlan::new(request, dry_run, epoch, needs_typed_name).on(subresource))
}
