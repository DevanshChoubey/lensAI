//! Cluster-changing actions, their dry run and their outcome (rules A4, A5).

use crate::{ActionRisk, ObjectRef, QueryError, ResourceKind};
use serde::{Deserialize, Serialize};

/// A cluster-changing action. Closed (rule A3): a new action must fail to compile until every
/// match over it decides its risk, effect and dry-run support.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Action {
    /// Delete one pod.
    DeletePod,
}

impl Action {
    /// What the action can do to the cluster (rule A4).
    pub fn risk(self) -> ActionRisk {
        match self {
            Self::DeletePod => ActionRisk::Destructive,
        }
    }

    /// The word on the action's button and dialog title.
    pub fn verb(self) -> &'static str {
        match self {
            Self::DeletePod => "Delete",
        }
    }

    /// The kind of object the action is aimed at.
    pub fn target_kind(self) -> ResourceKind {
        match self {
            Self::DeletePod => ResourceKind::Pod,
        }
    }

    /// Whether the API offers a server-side dry run for it (rule A4). When it does and the dry
    /// run is not accepted, the action does not run.
    pub fn supports_dry_run(self) -> bool {
        match self {
            Self::DeletePod => true,
        }
    }

    /// One sentence naming what the action does to `target`, shown in the confirmation (rule
    /// A4). A target without a namespace leaves the namespace out.
    pub fn effect(self, target: &ObjectRef) -> String {
        match self {
            Self::DeletePod => {
                let place = match &target.namespace {
                    Some(ns) => format!("{} in {ns} on {}", target.name, target.context),
                    None => format!("{} on {}", target.name, target.context),
                };
                format!("Deletes pod {place}. Its controller, if any, creates a replacement.")
            }
        }
    }
}

/// What the server-side dry run said (rule A4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DryRun {
    /// The server would accept the change. `summary` says what it would do.
    Accepted {
        /// What the server reported it would do.
        summary: String,
    },
    /// The server would refuse the change.
    Rejected(QueryError),
    /// No dry run exists for this action; `reason` says why.
    NotOffered {
        /// Why there was no dry run.
        reason: String,
    },
}

/// How a confirmed action ended (rule A5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionOutcome {
    /// The server accepted the change.
    Done {
        /// What happened, in words for the user.
        summary: String,
    },
    /// The object changed after it was shown. Never retried with the newer version (rule A5).
    Conflict {
        /// The resource version the user confirmed.
        confirmed_version: String,
        /// What the server said.
        message: String,
    },
    /// The change was not sent, and the cluster was not touched.
    Cancelled {
        /// Why it was stopped.
        reason: String,
    },
    /// The request failed.
    Failed(QueryError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ContextId;

    fn target(namespace: Option<&str>) -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: namespace.map(str::to_owned),
            kind: ResourceKind::Pod,
            name: "api-1".into(),
        }
    }

    #[test]
    fn deleting_a_pod_is_destructive_and_confirmed() {
        // provenance: derived from rule A4 (docs/engineering-rules.md): delete is destructive,
        // and destructive actions need confirmation.
        assert_eq!(Action::DeletePod.risk(), ActionRisk::Destructive);
        assert!(Action::DeletePod.risk().needs_confirmation());
        assert_eq!(Action::DeletePod.verb(), "Delete");
        assert_eq!(Action::DeletePod.target_kind(), ResourceKind::Pod);
    }

    #[test]
    fn delete_pod_offers_a_dry_run() {
        // provenance: derived from the Kubernetes API reference: DELETE accepts
        // `dryRun=All` (read 2026-11-29), and rule A4 says to use it where offered.
        assert!(Action::DeletePod.supports_dry_run());
    }

    #[test]
    fn the_effect_names_pod_namespace_and_context() {
        // provenance: derived from rule A4 (the confirmation names context, namespace, kind,
        // name, effect) and the wording fixed in docs/plans/wave-2.md.
        assert_eq!(
            Action::DeletePod.effect(&target(Some("payments"))),
            "Deletes pod api-1 in payments on staging-eu. \
             Its controller, if any, creates a replacement."
        );
    }

    #[test]
    fn the_effect_without_a_namespace_leaves_it_out() {
        // provenance: derived from the same wording; no namespace means no " in ...".
        assert_eq!(
            Action::DeletePod.effect(&target(None)),
            "Deletes pod api-1 on staging-eu. Its controller, if any, creates a replacement."
        );
    }
}
