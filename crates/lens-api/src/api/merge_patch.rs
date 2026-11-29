//! `Api::prepare_merge_patch` and `Api::confirm_merge_patch`: the generic gated patch (Wave 10),
//! sharing the confirmation gate of every other action (rules A4, A5).

use super::{Api, Ticket};
use crate::actions::Confirmation;
use crate::merge_patch::{MergePatchPlan, MergePatchRequest, target_of_patch};
use lens_core::{ActionOutcome, QueryError, QueryErrorKind};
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
        let span = tracing::info_span!(
            "prepare_merge_patch",
            context = %request.target.context,
            kind = %request.target.kind,
            namespace = ?request.target.namespace,
            name = %request.target.name,
        );
        let epoch = self.gate.epoch(&request.target.context);
        let needs_typed_name = self.gate.is_protected(&request.target.context);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            if request.resource_version.is_empty() {
                return Err(QueryError {
                    kind: QueryErrorKind::Other,
                    target: target_of_patch(&request.target),
                    message: "no resource version was given, so the change cannot be bound to \
                              the object that was shown"
                        .to_owned(),
                });
            }
            let dry_run = backend
                .prepare_merge_patch(&request.target, &request.resource_version, &request.patch)
                .await?;
            Ok(MergePatchPlan::new(
                request,
                dry_run,
                epoch,
                needs_typed_name,
            ))
        })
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
            let (target, version, patch) = plan.into_parts();
            backend.gated_merge_patch(&target, &version, &patch).await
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
