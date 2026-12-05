//! Deployments as rows: counts, rollout state and conditions. Everything here is worked out in
//! `kubecortex-api` (rule C5); the UI only draws it.

use crate::ConditionStatus;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One entry of a Deployment's `status.conditions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentCondition {
    /// The condition type: `Progressing`, `Available` or `ReplicaFailure`.
    pub kind: String,
    /// Its status.
    pub status: ConditionStatus,
    /// The machine-readable reason, empty when the server sent none.
    pub reason: String,
    /// The human-readable message, empty when the server sent none.
    pub message: String,
    /// `lastTransitionTime`, when the server sent one.
    pub last_transition: Option<SystemTime>,
}

/// Where a rollout stands, worked out from the `Progressing` and `ReplicaFailure` conditions
/// (rule A3: the reasons are open strings, so unknown ones are kept in `Other`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolloutState {
    /// `Progressing` is `True` with reason `NewReplicaSetAvailable`: the controller says the
    /// rollout finished. Readiness is shown separately: a finished rollout can still have
    /// replicas that are not ready.
    Complete,
    /// `Progressing` is `True` with reason `NewReplicaSetCreated`, `FoundNewReplicaSet` or
    /// `ReplicaSetUpdated`: replicas are being replaced.
    InProgress,
    /// `Progressing` is `False` with reason `ProgressDeadlineExceeded`: no progress within
    /// `spec.progressDeadlineSeconds`.
    Stalled,
    /// `ReplicaFailure` is `True`: the `ReplicaSet` could not create pods (for example, a quota).
    ReplicaFailure {
        /// The condition's reason, for example `FailedCreate`.
        reason: String,
    },
    /// A `Progressing` condition this app has no word for, for example reason `DeploymentPaused`.
    /// The reason as written, or the status when the reason is empty.
    Other(String),
    /// The server sent no `Progressing` condition (a brand-new object).
    Unknown,
}

impl RolloutState {
    /// Works the state out of `conditions`. Order: a missed deadline, then a replica failure,
    /// then the `Progressing` reason. No other field is consulted, so the state says what the
    /// Deployment controller reported, not what this app guesses.
    pub fn from_conditions(conditions: &[DeploymentCondition]) -> Self {
        let find = |kind: &str| conditions.iter().find(|c| c.kind == kind);
        let progressing = find("Progressing");
        if let Some(c) = progressing
            && c.status == ConditionStatus::False
            && c.reason == "ProgressDeadlineExceeded"
        {
            return Self::Stalled;
        }
        if let Some(c) = find("ReplicaFailure")
            && c.status == ConditionStatus::True
        {
            return Self::ReplicaFailure {
                reason: c.reason.clone(),
            };
        }
        let Some(c) = progressing else {
            return Self::Unknown;
        };
        match (&c.status, c.reason.as_str()) {
            (ConditionStatus::True, "NewReplicaSetAvailable") => Self::Complete,
            (
                ConditionStatus::True,
                "NewReplicaSetCreated" | "FoundNewReplicaSet" | "ReplicaSetUpdated",
            ) => Self::InProgress,
            (status, "") => Self::Other(format!("{status:?}")),
            (_, reason) => Self::Other(reason.to_owned()),
        }
    }
}

/// `spec.strategy`. Open Kubernetes string for the type (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeploymentStrategy {
    /// `RollingUpdate`, with its limits as written (a number or a percentage).
    RollingUpdate {
        /// `maxSurge`.
        max_surge: String,
        /// `maxUnavailable`.
        max_unavailable: String,
    },
    /// `Recreate`: all old pods stop before new ones start.
    Recreate,
    /// Any other type the server sent, kept as written.
    Other(String),
}

/// One row of the Deployments list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentRow {
    /// The deployment's namespace.
    pub namespace: String,
    /// The deployment's name.
    pub name: String,
    /// `spec.replicas`: how many pods are wanted. The server defaults it to 1 on write, so a
    /// read without it is a row error in the backend, never a guessed number.
    pub desired: u32,
    /// `status.readyReplicas`.
    pub ready: u32,
    /// `status.updatedReplicas`: pods on the newest template (the UP-TO-DATE column).
    pub updated: u32,
    /// `status.availableReplicas`.
    pub available: u32,
    /// Where the rollout stands.
    pub rollout: RolloutState,
    /// `spec.paused`.
    pub paused: bool,
    /// `spec.strategy`.
    pub strategy: DeploymentStrategy,
    /// The container images of the pod template, in container order.
    pub images: Vec<String>,
    /// `status.conditions`, in the order the server sent them.
    pub conditions: Vec<DeploymentCondition>,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cond(kind: &str, status: ConditionStatus, reason: &str) -> DeploymentCondition {
        DeploymentCondition {
            kind: kind.to_owned(),
            status,
            reason: reason.to_owned(),
            message: String::new(),
            last_transition: None,
        }
    }

    // provenance for every case below: `pending`. Derived from the Deployment controller's
    // condition reasons as listed in the Kubernetes docs, "Deployments > Deployment status"
    // (https://kubernetes.io/docs/concepts/workloads/controllers/deployment/); the page was
    // fetched 2026-11-29 but the excerpt did not reach that section, so the reason strings are
    // unconfirmed. Confirm against the page or a recorded kind cluster before Wave 3 closes.
    #[test]
    fn a_finished_rollout_is_complete() {
        let c = [
            cond(
                "Available",
                ConditionStatus::True,
                "MinimumReplicasAvailable",
            ),
            cond(
                "Progressing",
                ConditionStatus::True,
                "NewReplicaSetAvailable",
            ),
        ];
        assert_eq!(RolloutState::from_conditions(&c), RolloutState::Complete);
    }

    #[test]
    fn replacing_replicas_is_in_progress() {
        for reason in [
            "NewReplicaSetCreated",
            "FoundNewReplicaSet",
            "ReplicaSetUpdated",
        ] {
            let c = [cond("Progressing", ConditionStatus::True, reason)];
            assert_eq!(RolloutState::from_conditions(&c), RolloutState::InProgress);
        }
    }

    #[test]
    fn a_missed_deadline_is_stalled_even_with_a_replica_failure() {
        let c = [
            cond("ReplicaFailure", ConditionStatus::True, "FailedCreate"),
            cond(
                "Progressing",
                ConditionStatus::False,
                "ProgressDeadlineExceeded",
            ),
        ];
        assert_eq!(RolloutState::from_conditions(&c), RolloutState::Stalled);
    }

    #[test]
    fn a_replica_failure_names_its_reason() {
        let c = [
            cond("Progressing", ConditionStatus::True, "ReplicaSetUpdated"),
            cond("ReplicaFailure", ConditionStatus::True, "FailedCreate"),
        ];
        assert_eq!(
            RolloutState::from_conditions(&c),
            RolloutState::ReplicaFailure {
                reason: "FailedCreate".to_owned()
            }
        );
    }

    #[test]
    fn a_false_replica_failure_is_ignored() {
        let c = [
            cond("ReplicaFailure", ConditionStatus::False, "FailedCreate"),
            cond(
                "Progressing",
                ConditionStatus::True,
                "NewReplicaSetAvailable",
            ),
        ];
        assert_eq!(RolloutState::from_conditions(&c), RolloutState::Complete);
    }

    #[test]
    fn an_unknown_reason_is_kept_as_written() {
        let c = [cond(
            "Progressing",
            ConditionStatus::Unknown,
            "DeploymentPaused",
        )];
        assert_eq!(
            RolloutState::from_conditions(&c),
            RolloutState::Other("DeploymentPaused".to_owned())
        );
        // A known reason with an unexpected status is not trusted as Complete.
        let c = [cond(
            "Progressing",
            ConditionStatus::False,
            "NewReplicaSetAvailable",
        )];
        assert_eq!(
            RolloutState::from_conditions(&c),
            RolloutState::Other("NewReplicaSetAvailable".to_owned())
        );
    }

    #[test]
    fn no_progressing_condition_is_unknown_not_complete() {
        // derived from rule A1: absence of evidence is not "done".
        let c = [cond(
            "Available",
            ConditionStatus::True,
            "MinimumReplicasAvailable",
        )];
        assert_eq!(RolloutState::from_conditions(&c), RolloutState::Unknown);
        assert_eq!(RolloutState::from_conditions(&[]), RolloutState::Unknown);
    }
}
