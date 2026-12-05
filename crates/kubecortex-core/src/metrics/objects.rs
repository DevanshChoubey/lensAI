//! What the node, workload and PVC Metrics tabs are drawn from besides Prometheus (Wave 17):
//! a workload's pods resolved through owner references, a claim's facts, and the "now" figures
//! from metrics-server. Built by `kubecortex-api`; the UI only draws them (rule C5).

use super::WorkloadOwners;
use crate::{ObjectRef, PodPhase};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One pod a workload owns through its owner references.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadPod {
    /// The pod's name.
    pub name: String,
    /// Its phase.
    pub phase: PodPhase,
    /// The node it is scheduled on, when it is.
    pub node: Option<String>,
}

/// A workload resolved through the API's owner references (owner decision 21): what owns its
/// pods, and the pods that exist now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadResolution {
    /// The owners Prometheus is matched against through `kube_pod_owner`.
    pub owners: WorkloadOwners,
    /// The pods the owners have now, sorted by name.
    pub pods: Vec<WorkloadPod>,
}

/// A `PersistentVolumeClaim`'s phase (closed, rule A3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ClaimPhase {
    /// No volume is bound yet.
    Pending,
    /// A volume is bound.
    Bound,
    /// The bound volume is gone.
    Lost,
    /// Any other value the server sent, kept as written.
    Other(String),
}

impl ClaimPhase {
    /// Reads `status.phase` as Kubernetes writes it.
    #[must_use]
    pub fn from_status(text: &str) -> Self {
        match text {
            "Pending" => Self::Pending,
            "Bound" => Self::Bound,
            "Lost" => Self::Lost,
            other => Self::Other(other.to_owned()),
        }
    }

    /// The phase as Kubernetes writes it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Pending => "Pending",
            Self::Bound => "Bound",
            Self::Lost => "Lost",
            Self::Other(text) => text,
        }
    }
}

/// What the API says about a claim, for the PVC Metrics tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PvcFacts {
    /// The claim.
    pub claim: ObjectRef,
    /// Its phase.
    pub phase: ClaimPhase,
    /// `spec.resources.requests.storage` as written (`20Gi`), when set.
    pub requested: Option<String>,
    /// The bound volume's name, when bound.
    pub volume: Option<String>,
}

/// A node's CPU and memory now (owner decision 22: with no metrics-server, "now" stays unknown).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeNow {
    /// metrics-server's latest sample for the node.
    Sample {
        /// CPU in use, millicores, rounded up.
        cpu_millis: u64,
        /// Memory working set, bytes, rounded up.
        memory_bytes: u64,
        /// When metrics-server sampled it.
        at: SystemTime,
    },
    /// metrics-server answers but has no sample for this node.
    NoSample,
    /// The cluster does not serve `metrics.k8s.io`.
    NoMetricsServer,
    /// metrics-server could not be read; the reason as the API gave it.
    Unread(String),
}

/// One pod's figures inside a workload's "now".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodNow {
    /// The pod's name.
    pub pod: String,
    /// CPU in use, millicores, rounded up.
    pub cpu_millis: u64,
    /// Memory working set, bytes, rounded up.
    pub memory_bytes: u64,
}

/// A workload's CPU and memory now: an exact sum only when every pod has a sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkloadNow {
    /// Every pod has a sample: the sum over all of them.
    Total {
        /// Summed CPU, millicores.
        cpu_millis: u64,
        /// Summed memory, bytes.
        memory_bytes: u64,
        /// How many pods were summed.
        pods: usize,
        /// The oldest of the samples summed.
        at: SystemTime,
    },
    /// At least one pod has no sample, so there is no total; the pods that have one are listed.
    NoTotal {
        /// The first pod without a sample, with its phase.
        missing: String,
        /// Its phase.
        missing_phase: PodPhase,
        /// The pods with a sample, by name.
        per_pod: Vec<PodNow>,
    },
    /// The workload has no pods now.
    NoPods,
    /// The cluster does not serve `metrics.k8s.io`.
    NoMetricsServer,
    /// metrics-server could not be read; the reason as the API gave it.
    Unread(String),
}

#[cfg(test)]
mod tests {
    use super::ClaimPhase;

    #[test]
    fn claim_phases_read_back_as_written_and_keep_unknown_text() {
        for text in ["Pending", "Bound", "Lost", "Resizing"] {
            assert_eq!(ClaimPhase::from_status(text).as_str(), text);
        }
        assert_eq!(
            ClaimPhase::from_status("Resizing"),
            ClaimPhase::Other("Resizing".to_owned())
        );
    }
}
