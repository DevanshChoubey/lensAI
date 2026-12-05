//! `Api::prepare`, `Api::confirm` and the context controls: the one confirmation gate that the
//! UI, the CLI and MCP share (rules A4, A5, A10).

use super::{Api, Ticket};
use crate::actions::{ActionPlan, Confirmation, target_of};
use kubecortex_core::{
    Action, ActionOutcome, ContextId, ObjectRef, PodOwner, QueryError, QueryErrorKind, QueryResult,
};

impl Api {
    /// Reads `target`, asks the server for a dry run of `action` and returns a plan to show the
    /// user. Changes nothing on the cluster. The plan is bound to the context's current epoch
    /// and to the resource version the dry run saw (rule A5).
    pub fn prepare(
        &self,
        action: Action,
        target: ObjectRef,
    ) -> Ticket<Result<ActionPlan, QueryError>> {
        self.prepare_from(action, target, kubecortex_core::Origin::User)
    }

    /// [`Api::prepare`] for a plan that carries who asked for it. Only the proposal review
    /// passes an assistant origin; the checks are the same (rule A10).
    pub(crate) fn prepare_from(
        &self,
        action: Action,
        target: ObjectRef,
        origin: kubecortex_core::Origin,
    ) -> Ticket<Result<ActionPlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare",
            action = ?action,
            context = %target.context,
            kind = %target.kind,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let epoch = self.gate.epoch(&target.context);
        let needs_typed_name = self.gate.is_protected(&target.context);
        // A11: refused on production before the dry run, the pod read or any other call.
        let kind = crate::production::ChangeKind::of_action(action);
        if let Some(error) = self.a11_refusal(&target.context, target_of(&target), kind) {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let backend_call = match check_target(action, &target) {
            Some(refusal) => Err(refusal),
            None => Ok(self.backend.prepare(&action, &target)),
        };
        // A pod delete reads the pod once more, for who controls it (a display-only fact: a
        // failed read leaves the effect to hedge, it never blocks the plan).
        let owner_call = match (&action, &target.namespace) {
            (Action::DeletePod, Some(namespace)) => Some(self.backend.get_pod(
                &target.context,
                namespace,
                &target.name,
            )),
            _ => None,
        };
        self.spawn_ticket(span, async move {
            let (resource_version, dry_run) = backend_call?.await?;
            let owner = match owner_call {
                Some(read) => match read.await {
                    QueryResult::Value(pod) if pod.value.owner.is_some() => PodOwner::Owned,
                    QueryResult::Value(_) => PodOwner::Unowned,
                    QueryResult::Unsupported { .. } | QueryResult::Error(_) => PodOwner::Unknown,
                },
                None => PodOwner::Unknown,
            };
            if resource_version.is_empty() {
                return Err(error(
                    &target,
                    "the backend reported no resource version, so the action cannot be bound \
                     to the object that was shown",
                ));
            }
            Ok(ActionPlan::new(
                action,
                target,
                resource_version,
                dry_run,
                epoch,
                needs_typed_name,
                owner,
            )
            .with_origin(origin))
        })
    }

    /// Runs a prepared plan if the gate lets it through. The result is
    /// [`ActionOutcome::Cancelled`], and the cluster is not touched, when the context epoch
    /// changed since [`Api::prepare`], when the dry run is not accepted for an action that has
    /// one, or when the context is protected and `confirmation.typed_name` is not the target's
    /// name. Otherwise the backend runs it with the plan's resource version, and a changed
    /// object comes back as a conflict, never retried (rule A5).
    pub fn confirm(&self, plan: ActionPlan, confirmation: Confirmation) -> Ticket<ActionOutcome> {
        let span = tracing::info_span!(
            "confirm",
            action = ?plan.action(),
            context = %plan.target().context,
            kind = %plan.target().kind,
            namespace = ?plan.target().namespace,
            name = %plan.target().name,
        );
        let gate = std::sync::Arc::clone(&self.gate);
        let backend = std::sync::Arc::clone(&self.backend);
        let recorder = self.twin_recorder(
            plan.origin(),
            kubecortex_core::BoundTo {
                context: plan.target().context.clone(),
                namespace: plan.target().namespace.clone(),
                version: Some(plan.resource_version().to_owned()),
            },
        );
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "confirmation refused");
                return ActionOutcome::Cancelled { reason };
            }
            let outcome = backend
                .execute(&plan.action(), plan.target(), plan.resource_version())
                .await;
            if let Some(recorder) = recorder {
                recorder.record(&crate::twin::Ended::from(&outcome));
            }
            outcome
        })
    }

    /// Marks `context` protected (production, rule A11): every change there is then gated, and
    /// plans prepared before the call are refused too. Marking is free; clearing is not: `false`
    /// on a context that is production (marked here or listed in Settings) is refused, because
    /// turning production off needs the name typed ([`Api::turn_off_production`]). `false` on a
    /// context that is not production changes nothing and is `Ok`.
    ///
    /// # Errors
    ///
    /// [`crate::ProductionFlagError::NeedsTypedName`] when `protected` is false and `context` is
    /// production; the flag stays on.
    pub fn set_protected(
        &self,
        context: &ContextId,
        protected: bool,
    ) -> Result<(), crate::ProductionFlagError> {
        if protected {
            self.gate.set_protected(context, true);
            return Ok(());
        }
        if self.gate.is_protected(context) {
            return Err(crate::ProductionFlagError::NeedsTypedName {
                context: context.clone(),
            });
        }
        Ok(())
    }

    /// Cancels every pending confirmation for `context`: plans prepared before this call are
    /// refused by [`Api::confirm`]. The app calls it on context or namespace switch (rule A5).
    pub fn cancel_pending(&self, context: &ContextId) {
        self.gate.bump(context);
    }
}

/// Why the action cannot apply to `target`, found before any call to the cluster.
fn check_target(action: Action, target: &ObjectRef) -> Option<QueryError> {
    if target.kind != action.target_kind() {
        return Some(error(
            target,
            &format!(
                "{} applies to {} objects, not {}",
                action.verb(),
                action.target_kind(),
                target.kind
            ),
        ));
    }
    if let Action::ScaleDeployment { replicas } = action
        && i32::try_from(replicas).is_err()
    {
        return Some(error(
            target,
            &format!(
                "{replicas} replicas is more than the API accepts (at most {})",
                i32::MAX
            ),
        ));
    }
    if target.kind.is_namespaced() && target.namespace.is_none() {
        return Some(error(
            target,
            &format!("a {} needs a namespace", target.kind),
        ));
    }
    None
}

fn error(target: &ObjectRef, message: &str) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: message.to_owned(),
    }
}
