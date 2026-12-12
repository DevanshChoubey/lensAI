//! One prepared change, ready to show and confirm.

use super::copy::Upload;
use super::debug::DebugRequest;
use crate::actions::{Confirmation, ContextGate, gate_refusal_named};
use crate::production::ChangeKind;
use kubecortex_core::{
    ActionRisk, DryRun, GatedPatchTarget, ObjectOp, OpWords, WorkloadAction, WorkloadView,
};

/// What the plan sends when it is confirmed.
#[derive(Debug)]
pub(crate) enum Work {
    /// A change to the object itself.
    Object(ObjectOp),
    /// Add a debug container called `name`.
    Debug { request: DebugRequest, name: String },
    /// Copy local files into a container.
    Upload(Upload),
    /// A Wave 40 workload action: trigger, suspend, resume or set image.
    Workload(WorkloadAction),
}

/// The inputs of [`OpPlan::new`].
#[derive(Debug)]
pub(crate) struct Parts {
    pub(crate) work: Work,
    pub(crate) target: GatedPatchTarget,
    pub(crate) verb: &'static str,
    pub(crate) risk: ActionRisk,
    pub(crate) words: OpWords,
    pub(crate) dry_run: DryRun,
    pub(crate) resource_version: String,
    pub(crate) epoch: u64,
    /// The context was protected when the plan was prepared.
    pub(crate) protected: bool,
    /// The name must be typed whatever the context is (a namespace delete).
    pub(crate) always_typed: bool,
    pub(crate) kind: ChangeKind,
    /// The table and rollout a Wave 40 confirmation shows besides the effect.
    pub(crate) view: Option<WorkloadView>,
}

/// A change read, dry-run and ready to confirm. Opaque: only the `Api::prepare_*` methods make
/// one, so it always carries the version and context epoch it was prepared at (rule A5). Not
/// `Clone`: confirming consumes it.
#[derive(Debug)]
pub struct OpPlan {
    parts: Parts,
}

impl OpPlan {
    pub(crate) fn new(parts: Parts) -> Self {
        Self { parts }
    }

    /// The object, for the dialog's context, namespace, kind and name.
    pub fn target(&self) -> &GatedPatchTarget {
        &self.parts.target
    }

    /// The word on the button.
    pub fn verb(&self) -> &'static str {
        self.parts.verb
    }

    /// Its risk (rule A4).
    pub fn risk(&self) -> ActionRisk {
        self.parts.risk
    }

    /// What it does.
    pub fn effect(&self) -> &str {
        &self.parts.words.effect
    }

    /// What else to know before confirming.
    pub fn notes(&self) -> &[String] {
        &self.parts.words.notes
    }

    /// What the server's dry run said.
    pub fn dry_run(&self) -> &DryRun {
        &self.parts.dry_run
    }

    /// The version the real call is bound to; empty for a copy, which the API cannot bind.
    pub fn resource_version(&self) -> &str {
        &self.parts.resource_version
    }

    /// Whether the dialog must ask for the target's name.
    pub fn needs_typed_name(&self) -> bool {
        self.parts.protected || self.parts.always_typed
    }

    /// What A11 calls it.
    pub fn kind(&self) -> ChangeKind {
        self.parts.kind
    }

    /// What a workload confirmation shows besides the effect: the rows, the images, the rollout.
    pub fn view(&self) -> Option<&WorkloadView> {
        self.parts.view.as_ref()
    }

    /// The debug container this plan adds, when it is one.
    pub fn debug_container(&self) -> Option<&str> {
        match &self.parts.work {
            Work::Debug { name, .. } => Some(name),
            Work::Object(_) | Work::Upload(_) | Work::Workload(_) => None,
        }
    }

    pub(crate) fn into_parts(self) -> Parts {
        self.parts
    }

    /// Why it may not run now (see [`gate_refusal_named`]), or `None`.
    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        let parts = &self.parts;
        gate_refusal_named(
            &parts.target.context,
            &parts.target.name,
            parts.kind,
            parts.epoch,
            self.needs_typed_name(),
            confirmation,
            gate,
            || self.dry_run_refusal(),
        )
    }

    fn dry_run_refusal(&self) -> Option<String> {
        match (&self.parts.dry_run, &self.parts.work) {
            (DryRun::Accepted { .. }, _) | (DryRun::NotOffered { .. }, Work::Upload(_)) => None,
            (DryRun::Rejected(error), _) => Some(format!(
                "the server's dry run rejected this change: {}",
                error.message
            )),
            (
                DryRun::NotOffered { reason },
                Work::Object(_) | Work::Debug { .. } | Work::Workload(_),
            ) => Some(format!(
                "this change must be dry-run first and no dry run was offered: {reason}"
            )),
        }
    }
}
