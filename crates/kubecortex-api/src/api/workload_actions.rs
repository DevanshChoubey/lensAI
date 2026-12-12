//! `Api::prepare_workload_action`, `Api::prepare_trigger_cronjob` and `Api::workload_now`
//! (Wave 40): trigger a `CronJob`, suspend or resume it, set the image of containers. Every one
//! is an [`OpPlan`] confirmed through `Api::confirm_op`, the one gate of every other change
//! (rules A4, A5, A11). They are not proposable (rule A10): `ObjectOp`'s precedent.

use super::{Api, Ticket};
use crate::actions::target_of;
use crate::merge_patch::target_of_patch;
use crate::ops::{OpPlan, Parts, Work};
use crate::production::ChangeKind;
use kubecortex_core::{
    ActionFacts, GatedPatchTarget, ObjectRef, OpWords, QueryError, QueryErrorKind, QueryResult,
    Target, WorkloadAction, manual_job_name, workload_words,
};

fn other(target: Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target,
        message: message.into(),
    }
}

impl Api {
    /// Reads `target`, asks the server for a dry run of `action` and returns a plan to show.
    /// Changes nothing. What is not offered for the kind, and every change on a production
    /// context that is not a pull request, is refused before any call (rule A11).
    pub fn prepare_workload_action(
        &self,
        action: WorkloadAction,
        target: GatedPatchTarget,
    ) -> Ticket<Result<OpPlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare_workload_action", action = action.verb(), context = %target.context,
            kind = %target.kind, namespace = ?target.namespace, name = %target.name
        );
        let kind = ChangeKind::of_workload(&action);
        let shown = target_of_patch(&target);
        let refused = self
            .a11_refusal(&target.context, shown.clone(), kind)
            .or_else(|| action.refusal(&target).map(|why| other(shown.clone(), why)));
        if let Some(error) = refused {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let epoch = self.gate.epoch(&target.context);
        let protected = self.gate.is_protected(&target.context);
        let read = self.backend.prepare_workload_action(&action, &target);
        self.spawn_ticket(span, async move {
            let preview = read.await?;
            if preview.resource_version.is_empty() {
                return Err(other(
                    shown,
                    "the server returned the object without a resource version, so the change \
                     cannot be bound to it",
                ));
            }
            let words = workload_words(&action, &target, &preview.facts);
            Ok(OpPlan::new(Parts {
                verb: action.verb(),
                risk: action.risk(),
                words: OpWords {
                    effect: words.effect,
                    notes: words.notes,
                },
                view: Some(words.view),
                work: Work::Workload(action),
                target,
                dry_run: preview.dry_run,
                resource_version: preview.resource_version,
                epoch,
                protected,
                always_typed: false,
                kind,
            }))
        })
    }

    /// [`Api::prepare_workload_action`] for a trigger: the Job is named
    /// `<cronjob>-manual-HHMM` from the clock now (UTC), and that name, shown in the plan, is
    /// the name the Job is created with.
    pub fn prepare_trigger_cronjob(
        &self,
        target: GatedPatchTarget,
    ) -> Ticket<Result<OpPlan, QueryError>> {
        match manual_job_name(&target.name, self.clock.now()) {
            Ok(job_name) => {
                self.prepare_workload_action(WorkloadAction::TriggerCronJob { job_name }, target)
            }
            Err(error) => {
                let span = tracing::info_span!("prepare_trigger_cronjob", name = %target.name);
                let error = other(target_of_patch(&target), error.to_string());
                self.spawn_ticket(span, async move { Err(error) })
            }
        }
    }

    /// What `object` asks for now: its containers and images, a `CronJob`'s schedule and whether
    /// it is suspended. For the Set image form and the `CronJob` pane's Suspend or Resume button.
    pub fn workload_now(&self, object: &ObjectRef) -> Ticket<Result<ActionFacts, QueryError>> {
        let span =
            tracing::info_span!("workload_now", context = %object.context, name = %object.name);
        let target = target_of(object);
        let read = self.backend.get_yaml(object);
        self.spawn_ticket(span, async move {
            let text = match read.await {
                QueryResult::Value(read) => read.value,
                QueryResult::Unsupported { reason } => return Err(other(target, reason)),
                QueryResult::Error(error) => return Err(error),
            };
            let object: serde_json::Value = serde_yaml::from_str(&text)
                .map_err(|_| other(target.clone(), "the object could not be read"))?;
            Ok(ActionFacts::read(&object))
        })
    }
}
