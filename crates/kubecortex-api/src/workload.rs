//! Wave 40 workload actions below `Api`: what a backend reads before one, and the typed errors
//! the kube backend and the fixture share. See [`crate::Api::prepare_workload_action`].

use kubecortex_core::{ActionFacts, DryRun, GatedPatchTarget, QueryError, QueryErrorKind, Target};

/// What reading an object before a workload action found, with the dry run made at that version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkloadPreview {
    /// The version the dry run saw; the real call is bound to it (rule A5).
    pub resource_version: String,
    /// What the confirmation's words are worked out from.
    pub facts: ActionFacts,
    /// What the server said.
    pub dry_run: DryRun,
}

/// The `Target` a workload action's errors name.
pub(crate) fn shown(target: &GatedPatchTarget) -> Target {
    crate::merge_patch::target_of_patch(target)
}

/// The error of a backend that does not do workload actions.
pub(crate) fn not_wired(target: &GatedPatchTarget) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Unsupported,
        target: shown(target),
        message: "workload actions are not wired for this backend".to_owned(),
    }
}
