//! List rows for the screens. Every figure in them is worked out in `kubecortex-api` (rule C5); the UI
//! only draws them.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// A namespace's phase. Open Kubernetes string, so it keeps `Other` (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NamespacePhase {
    /// `Active`.
    Active,
    /// `Terminating`.
    Terminating,
    /// Any other value the server sent, kept as written.
    Other(String),
}

/// One row of the Namespaces list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceRow {
    /// The namespace name.
    pub name: String,
    /// Its phase.
    pub phase: NamespacePhase,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
}

/// A pod's phase (`status.phase`). Open Kubernetes string, so it keeps `Other` (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PodPhase {
    /// `Pending`.
    Pending,
    /// `Running`.
    Running,
    /// `Succeeded`.
    Succeeded,
    /// `Failed`.
    Failed,
    /// `Unknown`.
    Unknown,
    /// Any other value the server sent, kept as written.
    Other(String),
}

/// Ready containers out of all containers, as `kubectl get pods` counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyCount {
    /// Containers reporting ready.
    pub ready: u32,
    /// Containers in the pod spec (not counting init containers).
    pub total: u32,
}

/// One row of the Pods list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodRow {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod's name.
    pub name: String,
    /// `status.phase`.
    pub phase: PodPhase,
    /// The STATUS word `kubectl get pods` prints (`CrashLoopBackOff`, `Init:0/2`, `Completed`).
    pub status: String,
    /// Ready containers.
    pub ready: ReadyCount,
    /// Container restarts, summed over the pod's containers.
    pub restarts: u32,
    /// The node it is scheduled on, if any.
    pub node: Option<String>,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
}
