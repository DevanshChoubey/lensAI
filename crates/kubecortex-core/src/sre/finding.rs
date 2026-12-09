//! Findings: what a deterministic detector saw (rules A1, A2, C5). No model runs to make one.

use crate::{ContextId, Freshness, ObjectRef};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// How serious a finding or an incident is. A fixed engine table per detector, not a judgement of
/// impact. The order is the order of urgency (`High` is the greatest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    /// A routine check's note; never opens an incident.
    Info,
    /// Worth a look.
    Low,
    /// Needs attention soon.
    Medium,
    /// Broken now.
    High,
}

impl Severity {
    /// The word on a badge.
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }
}

/// The closed list of detectors (Wave 8 plan, "Detectors"). A new one must fail to compile until
/// every match handles it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DetectorKind {
    /// A pod's status is `CrashLoopBackOff`.
    CrashLoop,
    /// A pod's status is `ImagePullBackOff` or `ErrImagePull`.
    ImagePull,
    /// A pod has been pending past the grace period.
    PendingPod,
    /// A node's Ready condition is False or Unknown, held.
    NodeDown,
    /// A node reports memory, disk or PID pressure, held.
    NodePressure,
    /// A rollout is stuck, failing or unavailable.
    RolloutStuck,
    /// A container was `OOMKilled` three or more times in two hours.
    OomKill,
    /// A pod restarted; compared with a learned baseline.
    Restart,
    /// Probe failures in a window.
    ProbeFailing,
    /// A Helm release is pending or failed (release metadata only).
    HelmReleaseStuck,
    /// A cert-manager Certificate expires within 30 days.
    CertificateExpiry,
    /// Warning events well above their baseline.
    EventSpike,
    /// One replica, no disruption budget or no limits (daily routine).
    RiskyConfig,
    /// The control plane version nears the end of support (daily routine).
    VersionSupport,
    /// A volume claim is nearly full. No input exists: `Unsupported` for the whole wave.
    PvcNearFull,
    /// A pod, route or binding points at a `ConfigMap`, Secret (by name only), `ServiceAccount`,
    /// Service, `StorageClass` or Role that does not exist (Wave 32).
    BrokenReference,
    /// An object has had a deletion timestamp for longer than a threshold; its finalizers are
    /// named (Wave 32).
    StuckDeleting,
    /// A `LoadBalancer` Service has had no address for longer than a threshold (Wave 32).
    LoadBalancerNoAddress,
    /// A `PersistentVolume` is `Failed` or a claim is `Lost` (Wave 32).
    VolumeLost,
    /// A disruption budget has allowed no disruptions for longer than a threshold (Wave 32).
    DisruptionBudgetBlocking,
    /// A `Ready`-style condition is false on an operator's custom resource (Wave 32).
    OperatorConditionFalse,
    /// A controller's request to create pods was refused by quota or admission (Wave 32).
    AdmissionRefused,
    /// A pod is scheduled to a node but has not started, past the grace period (Wave 32).
    StuckAfterScheduling,
    /// A node's kubelet version is outside the version skew policy (Wave 32).
    KubeletSkew,
    /// An aggregated API (an `APIService`) is not `Available` (Wave 37).
    AggregatedApiUnavailable,
}

impl DetectorKind {
    /// Every detector, in the table's order: the twin's fifteen, then Wave 32's nine.
    pub const ALL: [Self; 25] = [
        Self::CrashLoop,
        Self::ImagePull,
        Self::PendingPod,
        Self::NodeDown,
        Self::NodePressure,
        Self::RolloutStuck,
        Self::OomKill,
        Self::Restart,
        Self::ProbeFailing,
        Self::HelmReleaseStuck,
        Self::CertificateExpiry,
        Self::EventSpike,
        Self::RiskyConfig,
        Self::VersionSupport,
        Self::PvcNearFull,
        Self::BrokenReference,
        Self::StuckDeleting,
        Self::LoadBalancerNoAddress,
        Self::VolumeLost,
        Self::DisruptionBudgetBlocking,
        Self::OperatorConditionFalse,
        Self::AdmissionRefused,
        Self::StuckAfterScheduling,
        Self::KubeletSkew,
        Self::AggregatedApiUnavailable,
    ];

    /// The words on a row ("Crash loop").
    pub fn label(self) -> &'static str {
        match self {
            Self::CrashLoop => "Crash loop",
            Self::ImagePull => "Image pull",
            Self::PendingPod => "Pending pod",
            Self::NodeDown => "Node down",
            Self::NodePressure => "Node pressure",
            Self::RolloutStuck => "Rollout stuck",
            Self::OomKill => "Out of memory",
            Self::Restart => "Restart",
            Self::ProbeFailing => "Probe failing",
            Self::HelmReleaseStuck => "Helm release stuck",
            Self::CertificateExpiry => "Certificate expiry",
            Self::EventSpike => "Event spike",
            Self::RiskyConfig => "Risky config",
            Self::VersionSupport => "Version support",
            Self::PvcNearFull => "Volume nearly full",
            Self::BrokenReference => "Broken reference",
            Self::StuckDeleting => "Stuck deleting",
            Self::LoadBalancerNoAddress => "Load balancer without address",
            Self::VolumeLost => "Volume lost",
            Self::DisruptionBudgetBlocking => "Disruption budget blocking",
            Self::OperatorConditionFalse => "Operator condition false",
            Self::AggregatedApiUnavailable => "Aggregated API unavailable",
            Self::AdmissionRefused => "Admission refused",
            Self::StuckAfterScheduling => "Stuck after scheduling",
            Self::KubeletSkew => "Kubelet version skew",
        }
    }

    /// A stable code, used in a finding's key and the store.
    pub fn code(self) -> &'static str {
        match self {
            Self::CrashLoop => "crash-loop",
            Self::ImagePull => "image-pull",
            Self::PendingPod => "pending-pod",
            Self::NodeDown => "node-down",
            Self::NodePressure => "node-pressure",
            Self::RolloutStuck => "rollout-stuck",
            Self::OomKill => "oom-kill",
            Self::Restart => "restart",
            Self::ProbeFailing => "probe-failing",
            Self::HelmReleaseStuck => "helm-release-stuck",
            Self::CertificateExpiry => "certificate-expiry",
            Self::EventSpike => "event-spike",
            Self::RiskyConfig => "risky-config",
            Self::VersionSupport => "version-support",
            Self::PvcNearFull => "pvc-near-full",
            Self::BrokenReference => "broken-reference",
            Self::StuckDeleting => "stuck-deleting",
            Self::LoadBalancerNoAddress => "load-balancer-no-address",
            Self::VolumeLost => "volume-lost",
            Self::DisruptionBudgetBlocking => "disruption-budget-blocking",
            Self::OperatorConditionFalse => "operator-condition-false",
            Self::AggregatedApiUnavailable => "aggregated-api-unavailable",
            Self::AdmissionRefused => "admission-refused",
            Self::StuckAfterScheduling => "stuck-after-scheduling",
            Self::KubeletSkew => "kubelet-skew",
        }
    }

    /// The fixed severity of the detector (a product choice, Wave 8 plan "Severity"). An incident
    /// takes its findings' maximum.
    pub fn severity(self) -> Severity {
        match self {
            Self::CrashLoop | Self::RolloutStuck | Self::NodeDown | Self::VolumeLost => {
                Severity::High
            }
            Self::ImagePull
            | Self::PendingPod
            | Self::NodePressure
            | Self::ProbeFailing
            | Self::HelmReleaseStuck
            | Self::CertificateExpiry
            | Self::BrokenReference
            | Self::LoadBalancerNoAddress
            | Self::OperatorConditionFalse
            | Self::AggregatedApiUnavailable
            | Self::AdmissionRefused
            | Self::StuckAfterScheduling => Severity::Medium,
            Self::Restart
            | Self::OomKill
            | Self::EventSpike
            | Self::StuckDeleting
            | Self::DisruptionBudgetBlocking
            | Self::KubeletSkew => Severity::Low,
            Self::RiskyConfig | Self::VersionSupport | Self::PvcNearFull => Severity::Info,
        }
    }

    /// Whether a finding of this detector can open an incident. The routine checks never do.
    pub fn opens_incident(self) -> bool {
        match self {
            Self::RiskyConfig | Self::VersionSupport | Self::PvcNearFull => false,
            Self::CrashLoop
            | Self::ImagePull
            | Self::PendingPod
            | Self::NodeDown
            | Self::NodePressure
            | Self::RolloutStuck
            | Self::OomKill
            | Self::Restart
            | Self::ProbeFailing
            | Self::HelmReleaseStuck
            | Self::CertificateExpiry
            | Self::EventSpike
            | Self::BrokenReference
            | Self::StuckDeleting
            | Self::LoadBalancerNoAddress
            | Self::VolumeLost
            | Self::DisruptionBudgetBlocking
            | Self::OperatorConditionFalse
            | Self::AggregatedApiUnavailable
            | Self::AdmissionRefused
            | Self::StuckAfterScheduling
            | Self::KubeletSkew => true,
        }
    }
}

/// The identity of a finding: derived from (context, detector, object), so the same condition is
/// the same finding on every run.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FindingKey(String);

impl FindingKey {
    /// The key of `detector`'s finding about `object`.
    pub fn new(context: &ContextId, detector: DetectorKind, object: &ObjectRef) -> Self {
        Self(format!(
            "{context}|{}|{}|{}|{}",
            detector.code(),
            object.namespace.as_deref().unwrap_or(""),
            object.kind,
            object.name
        ))
    }

    /// The key of `detector`'s finding about `subject`, anchored on `object`. For a thing
    /// [`ResourceKind`](crate::ResourceKind) has no variant for (a disruption budget, a
    /// Certificate, a custom resource): the anchor is the nearest closed-kind object and the
    /// subject names the thing, so two subjects on one anchor are two findings.
    pub fn for_subject(
        context: &ContextId,
        detector: DetectorKind,
        object: &ObjectRef,
        subject: &str,
    ) -> Self {
        Self(format!(
            "{}|{subject}",
            Self::new(context, detector, object).0
        ))
    }

    /// The key as text, for the store.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a reading is counted in. Closed, so a unit is never free text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadingUnit {
    /// A plain count.
    Count,
    /// Seconds.
    Seconds,
    /// Bytes.
    Bytes,
    /// Days.
    Days,
    /// No unit (text or a time).
    None,
}

/// One engine value. No floats (rule A8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadingValue {
    /// An integer.
    Int(i64),
    /// A word the engine took from the cluster (a status, a reason).
    Text(String),
    /// A time.
    Time(SystemTime),
}

/// One value the detector read, shown on the finding ("restarts: 17").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    /// What was read.
    pub what: String,
    /// Its value.
    pub value: ReadingValue,
    /// Its unit.
    pub unit: ReadingUnit,
}

/// Where a finding is in its life (Wave 8 plan, "Finding lifecycle").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingState {
    /// Seen on the last run.
    Open,
    /// Gone for two runs in a row, since this time.
    Cleared {
        /// When it was first not seen.
        since: SystemTime,
    },
    /// The rule holds but not yet for its hold time.
    Waiting {
        /// When it would open an incident if it still holds.
        opens_incident_at: SystemTime,
    },
}

/// What a detector saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Its identity across runs.
    pub key: FindingKey,
    /// Which detector.
    pub detector: DetectorKind,
    /// The object it is about.
    pub object: ObjectRef,
    /// The context it was seen on.
    pub context: ContextId,
    /// The namespace, when the object has one.
    pub namespace: Option<String>,
    /// How serious (an incident takes the maximum).
    pub severity: Severity,
    /// When the twin first saw it.
    pub first_seen: SystemTime,
    /// When the twin last saw it.
    pub last_seen: SystemTime,
    /// When the detector last checked (rule A2).
    pub checked_at: SystemTime,
    /// How current the input was. A dropped watch shows "stale since", never current.
    pub freshness: Freshness,
    /// The values behind it.
    pub readings: Vec<Reading>,
    /// Where it is in its life.
    pub state: FindingState,
}

/// Which findings to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindingFilter {
    /// Only this context.
    pub context: Option<ContextId>,
    /// Only this detector.
    pub detector: Option<DetectorKind>,
}

/// The findings answer: the list and whether it may be shown as current. While the twin is paused
/// or not started the list is the last run's and `current` is false (rule A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwinFindings {
    /// The findings, sorted by severity (highest first), then context, then key (rule A7).
    pub findings: Vec<Finding>,
    /// Whether the list is from a run in progress. False: "Nothing below is current".
    pub current: bool,
}
