//! Detector inputs the cluster reads do not give yet (Wave 8 interface requests IR-1 to IR-3,
//! `docs/interface-requests.md`). The shapes are frozen here so `ClusterBackend` can name them;
//! every backend answers `Unsupported { reason }` until the request is accepted and built (A1).

use crate::ObjectRef;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// IR-1: what a workload's spec says about its own resilience. `None` is "not read", never zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadConfig {
    /// The Deployment (or other controller).
    pub workload: ObjectRef,
    /// Desired replicas.
    pub replicas: u32,
    /// Whether a `PodDisruptionBudget` selects its pods; `None` when PDBs could not be listed.
    pub has_pdb: Option<bool>,
    /// Names of containers with no resource limit.
    pub containers_without_limit: Vec<String>,
}

/// IR-1: a cert-manager Certificate's `status.notAfter`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertificateStatus {
    /// The Certificate.
    pub certificate: ObjectRef,
    /// When it expires; `None` when the status has not been set yet (not issued).
    pub not_after: Option<SystemTime>,
}

/// IR-2: one pod's resource use from `metrics.k8s.io`. Exact integers (rule A8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodUsage {
    /// The pod.
    pub pod: ObjectRef,
    /// CPU in use, in millicores, rounded up.
    pub cpu_millis: u64,
    /// Memory in use, in bytes, rounded up.
    pub memory_bytes: u64,
    /// When metrics-server sampled it.
    pub at: SystemTime,
}

/// IR-3: the controlling Deployment (or `StatefulSet`, `DaemonSet`, `Job`) of a pod, resolved
/// through its `ReplicaSet`. `None` when the owner chain ends elsewhere: never guessed from names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodController {
    /// The pod.
    pub pod: ObjectRef,
    /// Its controlling workload, when the chain is known.
    pub workload: Option<ObjectRef>,
}
