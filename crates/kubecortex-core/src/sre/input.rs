//! Detector inputs the cluster reads do not give yet (Wave 8 interface requests IR-1 to IR-3,
//! `docs/interface-requests.md`). The shapes are frozen here so `ClusterBackend` can name them;
//! every backend answers `Unsupported { reason }` until the request is accepted and built (A1).

use crate::{Freshness, ObjectRef};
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

/// One detector input: rows with how current they are, or why they were not read (rule A1). An
/// input that is `Unsupported` is never an empty list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input<T> {
    /// The rows, and how current they are.
    Read {
        /// The rows.
        rows: Vec<T>,
        /// How current they are (rule A2).
        freshness: Freshness,
    },
    /// The input was not read.
    Unsupported {
        /// Why, in words for a coverage line.
        reason: String,
    },
}

impl<T> Input<T> {
    /// A live-or-snapshot read.
    pub fn read(rows: Vec<T>, freshness: Freshness) -> Self {
        Self::Read { rows, freshness }
    }

    /// An input that was not read.
    pub fn unsupported(reason: impl Into<String>) -> Self {
        Self::Unsupported {
            reason: reason.into(),
        }
    }
}

/// The kinds a reference can point at (design section 1, `BrokenReference`). Closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReferenceKind {
    /// A `ConfigMap`.
    ConfigMap,
    /// A `Secret`, by name only.
    Secret,
    /// A `ServiceAccount`.
    ServiceAccount,
    /// A `Service`.
    Service,
    /// A `StorageClass`.
    StorageClass,
    /// A `Role`.
    Role,
}

impl ReferenceKind {
    /// The Kubernetes kind name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfigMap => "ConfigMap",
            Self::Secret => "Secret",
            Self::ServiceAccount => "ServiceAccount",
            Self::Service => "Service",
            Self::StorageClass => "StorageClass",
            Self::Role => "Role",
        }
    }
}

/// Whether the referenced object was found. A refused read is `Unknown`, never `Missing`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    /// The object exists.
    Found,
    /// The object does not exist (the read worked and it was absent).
    Missing,
    /// The read was refused or failed: nobody knows.
    Unknown {
        /// Why (forbidden, not served).
        reason: String,
    },
}

/// IR-5: one reference from an object to another, and whether the target exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceCheck {
    /// The referring object (a pod, an Ingress, a binding).
    pub from: ObjectRef,
    /// What it points at.
    pub to_kind: ReferenceKind,
    /// The target's name.
    pub to_name: String,
    /// The target's namespace; `None` for a cluster-scoped kind.
    pub to_namespace: Option<String>,
    /// Whether it exists.
    pub presence: Presence,
}

/// IR-6: an object marked for deletion that is still there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletingObject {
    /// The object.
    pub object: ObjectRef,
    /// `metadata.deletionTimestamp`.
    pub deletion_requested: SystemTime,
    /// `metadata.finalizers`, as written.
    pub finalizers: Vec<String>,
}

/// IR-7: a `LoadBalancer` Service and whether it has an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceLoadBalancer {
    /// The Service.
    pub service: ObjectRef,
    /// `metadata.creationTimestamp`.
    pub created: SystemTime,
    /// Whether `status.loadBalancer.ingress` holds an address.
    pub has_address: bool,
}

/// A volume or claim phase (Kubernetes' words). Open string, so `Other` is kept (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumePhase {
    /// `Pending`.
    Pending,
    /// `Available` (a volume).
    Available,
    /// `Bound`.
    Bound,
    /// `Released` (a volume).
    Released,
    /// `Failed` (a volume).
    Failed,
    /// `Lost` (a claim).
    Lost,
    /// A phase this build does not know.
    Other(String),
}

/// IR-7: a `PersistentVolume` or `PersistentVolumeClaim` and its phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeState {
    /// The volume or claim (`ResourceKind::PersistentVolume` or `PersistentVolumeClaim`).
    pub object: ObjectRef,
    /// Its phase.
    pub phase: VolumePhase,
}

/// IR-8: a disruption budget's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetState {
    /// The nearest closed-kind object (its namespace).
    pub anchor: ObjectRef,
    /// The budget's name.
    pub budget: String,
    /// `status.disruptionsAllowed`.
    pub disruptions_allowed: i32,
    /// When `disruptionsAllowed` became 0 (the transition time of the budget's `DisruptionAllowed`
    /// condition); `None` when the cluster gave no time.
    pub blocked_since: Option<SystemTime>,
}

/// The operator families whose custom resources the app reads (design section 1). Closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OperatorKind {
    /// cert-manager.
    CertManager,
    /// Argo CD.
    ArgoCd,
    /// Flux.
    Flux,
    /// Argo Rollouts.
    ArgoRollouts,
    /// Gateway API.
    GatewayApi,
}

impl OperatorKind {
    /// The words on a row.
    pub fn label(self) -> &'static str {
        match self {
            Self::CertManager => "cert-manager",
            Self::ArgoCd => "Argo CD",
            Self::Flux => "Flux",
            Self::ArgoRollouts => "Argo Rollouts",
            Self::GatewayApi => "Gateway API",
        }
    }
}

/// IR-8: a `Ready`-style condition that is false on an operator's custom resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorCondition {
    /// Whose resource.
    pub operator: OperatorKind,
    /// The nearest closed-kind object (its namespace).
    pub anchor: ObjectRef,
    /// The resource as `Kind/name`.
    pub subject: String,
    /// The condition's type (`Ready`).
    pub condition: String,
    /// Its reason, as written by the controller (untrusted text).
    pub reason: String,
    /// When it became false.
    pub false_since: SystemTime,
}

/// Wave 37: an `APIService` (an aggregated API) whose `Available` condition is not true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiServiceState {
    /// The `APIService` name, `v1beta1.metrics.example.com`.
    pub name: String,
    /// The Service that backs it (`spec.service`); the row is about this object.
    pub backing: ObjectRef,
    /// The `Available` condition's reason, as written by the controller (untrusted text).
    pub reason: String,
    /// The `Available` condition's message (untrusted text).
    pub message: String,
    /// When `Available` became false.
    pub false_since: SystemTime,
}

/// A container kill the engine saw (the engine's own log: a kill while the app was closed is
/// unknown, not zero).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OomSighting {
    /// The pod.
    pub pod: ObjectRef,
    /// The container.
    pub container: String,
    /// When the engine saw the `OOMKilled` termination.
    pub at: SystemTime,
}

/// What a pod's restarts normally look like, from the engine's own readings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestartBaseline {
    /// The pod's workload (or the pod when unknown).
    pub pod: ObjectRef,
    /// How many days of readings the baseline rests on.
    pub days_covered: u32,
    /// The most restarts a pod of it showed in the baseline.
    pub normal_max: u32,
}

/// Warning events in the last hour in one namespace, with the baseline's upper bound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRate {
    /// The namespace (`ResourceKind::Namespace`).
    pub anchor: ObjectRef,
    /// Warning events seen in the last hour.
    pub warnings_last_hour: u32,
    /// The baseline's upper bound per hour; `None` when there is no baseline.
    pub upper_bound_per_hour: Option<u32>,
}

/// One entry of a provider's support table: the end of support of a Kubernetes minor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupportEntry {
    /// Major version.
    pub major: u32,
    /// Minor version.
    pub minor: u32,
    /// When support ends.
    pub end_of_support: SystemTime,
}

/// What kind of change a [`ChangeEvent`] is (design section 2, "What changed before"). Closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ChangeSource {
    /// A workload rollout.
    Rollout,
    /// A Helm revision.
    HelmRevision,
    /// An Argo CD or Flux sync.
    GitOpsSync,
    /// A spec change recorded while watching.
    SpecChange,
}

impl ChangeSource {
    /// The words on a row.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rollout => "Rollout",
            Self::HelmRevision => "Helm revision",
            Self::GitOpsSync => "GitOps sync",
            Self::SpecChange => "Spec change",
        }
    }
}

/// One recorded change: kind, name, revision, time. No values, no manifests (design D7 call).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEvent {
    /// What kind of change.
    pub source: ChangeSource,
    /// The object (or the release's namespace object) it changed.
    pub subject: ObjectRef,
    /// The release or application name, when the change belongs to one.
    pub name: String,
    /// A revision or commit label, as recorded.
    pub revision: Option<String>,
    /// When it happened.
    pub at: SystemTime,
}
