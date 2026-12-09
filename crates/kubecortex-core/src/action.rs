//! Cluster-changing actions, their dry run and their outcome (rules A4, A5).

use crate::{ActionRisk, ObjectRef, QueryError, ResourceKind};
use serde::{Deserialize, Serialize};

/// A cluster-changing action. Closed (rule A3): a new action must fail to compile until every
/// match over it decides its risk, effect and dry-run support.
///
/// Every action goes through `Api::prepare` and `Api::confirm`, whatever its risk: kubecortex
/// itself confirms scale, restart and cordon, and this app never confirms less than kubecortex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Action {
    /// Delete one pod.
    DeletePod,
    /// Evict one pod through the Eviction API, which a `PodDisruptionBudget` can refuse (Wave 36).
    EvictPod,
    /// Set a deployment's replica count.
    ScaleDeployment {
        /// The new `spec.replicas`. The API takes an `int32`, so values above `i32::MAX` are
        /// refused by `Api::prepare`.
        replicas: u32,
    },
    /// Rolling restart: stamp the pod template so every pod is replaced.
    RestartDeployment,
    /// Mark a node unschedulable (`spec.unschedulable = true`). Running pods stay.
    CordonNode,
    /// Mark a node schedulable again (`spec.unschedulable = false`).
    UncordonNode,
    /// Cordon a node, then evict its pods through the Eviction API, which honours
    /// `PodDisruptionBudgets`. Not atomic: see [`ActionOutcome::Partial`].
    DrainNode,
}

impl Action {
    /// What the action can do to the cluster (rule A4). Scaling to zero is destructive (the
    /// rule lists it); scaling to any other count is a write.
    pub fn risk(self) -> ActionRisk {
        match self {
            Self::DeletePod
            | Self::EvictPod
            | Self::DrainNode
            | Self::ScaleDeployment { replicas: 0 } => ActionRisk::Destructive,
            Self::ScaleDeployment { replicas: _ }
            | Self::RestartDeployment
            | Self::CordonNode
            | Self::UncordonNode => ActionRisk::Write,
        }
    }

    /// The word on the action's button and dialog title.
    pub fn verb(self) -> &'static str {
        match self {
            Self::DeletePod => "Delete",
            Self::EvictPod => "Evict",
            Self::ScaleDeployment { .. } => "Scale",
            Self::RestartDeployment => "Restart",
            Self::CordonNode => "Cordon",
            Self::UncordonNode => "Uncordon",
            Self::DrainNode => "Drain",
        }
    }

    /// The kind of object the action is aimed at.
    pub fn target_kind(self) -> ResourceKind {
        match self {
            Self::DeletePod | Self::EvictPod => ResourceKind::Pod,
            Self::ScaleDeployment { .. } | Self::RestartDeployment => ResourceKind::Deployment,
            Self::CordonNode | Self::UncordonNode | Self::DrainNode => ResourceKind::Node,
        }
    }

    /// Whether the API offers a server-side dry run for it (rule A4). When it does and the dry
    /// run is not accepted, the action does not run.
    ///
    /// Drain is `true` although no single API call drains: its two calls (a node patch and one
    /// Eviction per pod) each take `dryRun`, so the backend can preview the whole drain. If a
    /// server refuses the eviction dry run, the backend reports `NotOffered` and the gate then
    /// refuses the drain: failing closed, never draining without a preview.
    pub fn supports_dry_run(self) -> bool {
        match self {
            Self::DeletePod
            | Self::EvictPod
            | Self::ScaleDeployment { .. }
            | Self::RestartDeployment
            | Self::CordonNode
            | Self::UncordonNode
            | Self::DrainNode => true,
        }
    }

    /// One sentence naming what the action does to `target`, shown in the confirmation (rule
    /// A4). A target without a namespace leaves the namespace out. It does not know who owns a
    /// pod, so a pod delete hedges ([`PodOwner::Unknown`]); `Api::prepare` reads the pod and uses
    /// [`Action::effect_with`].
    pub fn effect(self, target: &ObjectRef) -> String {
        self.effect_with(target, PodOwner::Unknown)
    }

    /// [`Action::effect`] with what is known about who controls the pod being deleted. Only
    /// [`Action::DeletePod`] reads `owner`.
    pub fn effect_with(self, target: &ObjectRef, owner: PodOwner) -> String {
        let place = match &target.namespace {
            Some(ns) => format!("{} in {ns} on {}", target.name, target.context),
            None => format!("{} on {}", target.name, target.context),
        };
        match self {
            Self::DeletePod => match owner {
                PodOwner::Unowned => format!(
                    "Deletes pod {place}. Nothing owns it, so nothing recreates it, and any \
                     shell still attached to it ends."
                ),
                PodOwner::Owned | PodOwner::Unknown => {
                    format!("Deletes pod {place}. Its controller, if any, creates a replacement.")
                }
            },
            Self::EvictPod => format!(
                "Evicts pod {place} through the eviction API. A PodDisruptionBudget can refuse \
                 it; then nothing happens and you see why. Its controller, if any, creates a \
                 replacement."
            ),
            Self::ScaleDeployment { replicas: 0 } => format!(
                "Scales deployment {place} to 0 replicas. All its pods are deleted and nothing \
                 serves until it is scaled up again."
            ),
            Self::ScaleDeployment { replicas } => {
                format!("Sets deployment {place} to {replicas} replicas.")
            }
            Self::RestartDeployment => format!(
                "Restarts deployment {place}: every pod is replaced, following the deployment's \
                 update strategy (Recreate stops all pods first)."
            ),
            Self::CordonNode => format!(
                "Cordons node {place}: no new pods are scheduled on it. Pods already running \
                 there stay."
            ),
            Self::UncordonNode => {
                format!("Uncordons node {place}: the scheduler may place new pods on it again.")
            }
            Self::DrainNode => format!(
                "Drains node {place}: cordons it, then evicts its pods, respecting \
                 PodDisruptionBudgets. DaemonSet and static pods stay. Pods without a controller \
                 are not recreated, and data in their emptyDir volumes is lost."
            ),
        }
    }
}

/// Whether a pod has a controller, as far as the read that prepared its delete could tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PodOwner {
    /// A controller owns it, so it will be recreated.
    Owned,
    /// No controller owns it, so nothing recreates it.
    Unowned,
    /// The pod could not be read for this, so the confirmation says no more than it knows.
    Unknown,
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
    /// Part of the change ran and part did not (rule A1): a drain that cordoned the node but
    /// left pods behind. Nothing is rolled back.
    Partial {
        /// What was done, in words for the user.
        done: String,
        /// What was not done, one entry per item (for example a pod a budget blocked), sorted.
        remaining: Vec<String>,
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

    fn node() -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: None,
            kind: ResourceKind::Node,
            name: "node-a".into(),
        }
    }

    fn deployment() -> ObjectRef {
        ObjectRef {
            kind: ResourceKind::Deployment,
            name: "checkout-api".into(),
            ..target(Some("checkout"))
        }
    }

    const ALL: [Action; 7] = [
        Action::DeletePod,
        Action::ScaleDeployment { replicas: 3 },
        Action::ScaleDeployment { replicas: 0 },
        Action::RestartDeployment,
        Action::CordonNode,
        Action::UncordonNode,
        Action::DrainNode,
    ];

    #[test]
    fn risk_follows_rule_a4() {
        // provenance: derived from rule A4 (docs/engineering-rules.md): drain and scale to zero
        // are listed as destructive; delete is destructive. Scale to another count, restart and
        // cordon change the cluster and can be undone by another write, and KubeCortex marks them
        // MUTATING, not DESTRUCTIVE (kubecortex-kube actions.rs at e46211d0).
        assert_eq!(Action::DrainNode.risk(), ActionRisk::Destructive);
        assert_eq!(
            Action::ScaleDeployment { replicas: 0 }.risk(),
            ActionRisk::Destructive
        );
        assert_eq!(
            Action::ScaleDeployment { replicas: 1 }.risk(),
            ActionRisk::Write
        );
        assert_eq!(Action::RestartDeployment.risk(), ActionRisk::Write);
        assert_eq!(Action::CordonNode.risk(), ActionRisk::Write);
        assert_eq!(Action::UncordonNode.risk(), ActionRisk::Write);
    }

    #[test]
    fn verbs_and_target_kinds() {
        // provenance: derived from the mock's confirm copy (design/mock/index.html CONFIRMS:
        // "Drain node") and the Kubernetes API: scale and restart act on Deployments, cordon and
        // drain on Nodes.
        let got: Vec<(&str, ResourceKind)> =
            ALL.iter().map(|a| (a.verb(), a.target_kind())).collect();
        assert_eq!(
            got,
            [
                ("Delete", ResourceKind::Pod),
                ("Scale", ResourceKind::Deployment),
                ("Scale", ResourceKind::Deployment),
                ("Restart", ResourceKind::Deployment),
                ("Cordon", ResourceKind::Node),
                ("Uncordon", ResourceKind::Node),
                ("Drain", ResourceKind::Node),
            ]
        );
    }

    #[test]
    fn every_action_offers_a_dry_run() {
        // provenance: derived from the Kubernetes API reference: PATCH, DELETE and Eviction
        // create accept `dryRun=All` (kube-core 4.2.1 `EvictParams.post_options.dry_run` can
        // send it for an eviction). That the API server honours dryRun on Eviction is `pending`:
        // not yet observed on a recorded cluster (Wave 3 KubeCortex task).
        assert!(ALL.iter().all(|a| a.supports_dry_run()));
    }

    #[test]
    fn scale_and_restart_effects_name_the_target_and_the_new_count() {
        // provenance: derived from rule A4 (context, namespace, kind, name, effect) and the
        // mock's wording for delete-deploy/drain in design/mock/index.html CONFIRMS.
        let d = deployment();
        assert_eq!(
            Action::ScaleDeployment { replicas: 5 }.effect(&d),
            "Sets deployment checkout-api in checkout on staging-eu to 5 replicas."
        );
        assert_eq!(
            Action::ScaleDeployment { replicas: 0 }.effect(&d),
            "Scales deployment checkout-api in checkout on staging-eu to 0 replicas. All its pods \
             are deleted and nothing serves until it is scaled up again."
        );
        assert!(Action::RestartDeployment.effect(&d).starts_with(
            "Restarts deployment checkout-api in checkout on staging-eu: every pod is replaced"
        ));
    }

    #[test]
    fn node_effects_have_no_namespace_and_say_what_drain_loses() {
        // provenance: derived from the mock's drain copy ("cordoned, then its pods are evicted,
        // respecting disruption budgets. DaemonSet and static pods stay") plus the Kubernetes
        // docs on eviction: a pod with no controller is not recreated, and emptyDir data goes
        // with the pod (rule A4: the effect must not understate).
        assert_eq!(
            Action::CordonNode.effect(&node()),
            "Cordons node node-a on staging-eu: no new pods are scheduled on it. Pods already \
             running there stay."
        );
        assert_eq!(
            Action::UncordonNode.effect(&node()),
            "Uncordons node node-a on staging-eu: the scheduler may place new pods on it again."
        );
        let drain = Action::DrainNode.effect(&node());
        assert!(drain.starts_with("Drains node node-a on staging-eu: cordons it, then evicts"));
        assert!(drain.contains("DaemonSet and static pods stay"));
        assert!(drain.contains("emptyDir"));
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
    fn an_unowned_pods_delete_says_nothing_recreates_it() {
        // provenance: derived from the mock's CONFIRMS["delete-shell-pod"] effect, "Nothing owns
        // it, so nothing recreates it, and any shell still attached to it ends."
        assert_eq!(
            Action::DeletePod.effect_with(&target(Some("payments")), PodOwner::Unowned),
            "Deletes pod api-1 in payments on staging-eu. Nothing owns it, so nothing recreates \
             it, and any shell still attached to it ends."
        );
        // An owned or unknown pod keeps the sentence that is true either way.
        for owner in [PodOwner::Owned, PodOwner::Unknown] {
            assert_eq!(
                Action::DeletePod.effect_with(&target(None), owner),
                Action::DeletePod.effect(&target(None)),
            );
        }
    }

    #[test]
    fn the_effect_without_a_namespace_leaves_it_out() {
        // provenance: derived from the same wording; no namespace means no " in ...".
        assert_eq!(
            Action::DeletePod.effect(&target(None)),
            "Deletes pod api-1 on staging-eu. Its controller, if any, creates a replacement."
        );
    }

    #[test]
    fn an_eviction_is_destructive_asks_first_and_names_the_budget() {
        // provenance: derived from design/mock/index.html `CONFIRMS.evict` ("Eviction respects
        // PodDisruptionBudgets. If a budget blocks it, nothing happens and you see why.") and the
        // mock's capability list (`propose.evict`, "Destructive"); the Eviction API creates an
        // `Eviction` on `pods/<name>/eviction` (https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/,
        // read 2026-12-09), and the dry run is `dryRun=All`.
        assert_eq!(Action::EvictPod.risk(), ActionRisk::Destructive);
        assert!(Action::EvictPod.risk().needs_confirmation());
        assert_eq!(Action::EvictPod.verb(), "Evict");
        assert_eq!(Action::EvictPod.target_kind(), ResourceKind::Pod);
        assert!(Action::EvictPod.supports_dry_run());
        let effect = Action::EvictPod.effect(&target(Some("shop")));
        assert!(
            effect.starts_with("Evicts pod api-1 in shop on staging-eu through the eviction API.")
        );
        assert!(effect.contains("PodDisruptionBudget can refuse it; then nothing happens"));
    }
}
