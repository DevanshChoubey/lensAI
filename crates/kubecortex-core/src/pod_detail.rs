//! What the pod detail panel shows beyond a list row. Worked out in `kubecortex-api` (rule C5).

use crate::PodRow;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// A pod with the fields of its detail panel. Unknown fields stay in the YAML view (rule A9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodDetail {
    /// The list row for the same pod, so both views agree.
    pub row: PodRow,
    /// `metadata.labels`, sorted by key (rule A7).
    pub labels: BTreeMap<String, String>,
    /// `metadata.annotations`, sorted by key.
    pub annotations: BTreeMap<String, String>,
    /// The containers in the pod spec, in spec order.
    pub containers: Vec<ContainerDetail>,
    /// `status.conditions`, in the order the server sent them.
    pub conditions: Vec<PodCondition>,
    /// The controlling owner reference, if any.
    pub owner: Option<OwnerRef>,
    /// `status.podIP`, once assigned.
    pub pod_ip: Option<String>,
    /// `status.qosClass`.
    pub qos_class: Option<String>,
    /// `spec.serviceAccountName`.
    pub service_account: Option<String>,
}

/// An owner reference: what controls the pod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerRef {
    /// The owner's kind, for example `ReplicaSet`.
    pub kind: String,
    /// The owner's name.
    pub name: String,
}

/// One container's spec and status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerDetail {
    /// The container name.
    pub name: String,
    /// The image reference as written in the spec.
    pub image: String,
    /// `status.containerStatuses[].ready`.
    pub ready: bool,
    /// How many times the container restarted.
    pub restarts: u32,
    /// Its current state.
    pub state: ContainerState,
    /// How it last ended, when it has restarted.
    pub last_termination: Option<ContainerState>,
}

/// A container's state. Closed: the API defines exactly these three, plus `Unknown` for a status
/// the server did not fill in (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerState {
    /// Running since `started`.
    Running {
        /// `state.running.startedAt`.
        started: Option<SystemTime>,
    },
    /// Not running yet, or waiting to restart.
    Waiting {
        /// `state.waiting.reason`, for example `CrashLoopBackOff`.
        reason: String,
        /// `state.waiting.message`.
        message: String,
    },
    /// Ended.
    Terminated {
        /// `state.terminated.reason`, for example `Error`.
        reason: String,
        /// `state.terminated.exitCode`.
        exit_code: i32,
        /// `state.terminated.finishedAt`.
        finished: Option<SystemTime>,
    },
    /// The server reported no state.
    Unknown,
}

/// A condition's status. Open Kubernetes string, so it keeps `Other` (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConditionStatus {
    /// `True`.
    True,
    /// `False`.
    False,
    /// `Unknown`.
    Unknown,
    /// Any other value the server sent, kept as written.
    Other(String),
}

/// One entry of `status.conditions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodCondition {
    /// The condition type, for example `Ready` or `PodScheduled`.
    pub kind: String,
    /// Its status.
    pub status: ConditionStatus,
    /// The machine-readable reason, empty when the server sent none.
    pub reason: String,
    /// The human-readable message, empty when the server sent none.
    pub message: String,
}
