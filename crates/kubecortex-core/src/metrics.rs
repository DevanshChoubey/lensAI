//! Metrics history from a Prometheus the cluster already runs (Wave 16, `docs/plans/wave-16.md`).
//!
//! The model never writes `PromQL`: everything that asks for a metric names a [`MetricQuery`], a
//! closed enum, and `kubecortex-api` holds the one table that turns it into a query. Values are integers
//! in a [`MetricUnit`] (rule A8), read exactly from Prometheus's decimal strings by
//! [`crate::parse_sample_scaled`] and rounded up. Every way a source can fail is its own
//! [`MetricsSourceStatus`] (rule A1).

use crate::ObjectRef;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod external;
mod objects;
mod shown;
mod view;
pub use external::{
    AwsCredentials, ExternalAuth, ExternalFailure, ExternalPrometheus, ExternalTest,
};
pub use objects::{
    ClaimPhase, NodeNow, PodNow, PvcFacts, WorkloadNow, WorkloadPod, WorkloadResolution,
};
pub use shown::ShownUnit;
pub use view::{ExporterCheck, ForwardedPod, MetricsSourceView, ReplacedPod, UnreachableCause};

/// The unit a metric's integers are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MetricUnit {
    /// Thousandths of a CPU core. Prometheus reports cores, so values are scaled by 1000.
    Millicores,
    /// Bytes.
    Bytes,
    /// Bytes per second.
    BytesPerSecond,
    /// A count (restarts, OOM kills, pods), or a 0/1 gauge whose labels carry the meaning.
    Count,
    /// Thousandths of a request per second (Wave 38). Prometheus reports requests per second, so
    /// values are scaled by 1000.
    MilliPerSecond,
    /// Parts per million of a share (Wave 38): 1 000 000 is all of it. Prometheus reports a ratio
    /// from 0 to 1, so values are scaled by 10^6.
    PartsPerMillion,
    /// Milliseconds (Wave 38).
    Milliseconds,
}

impl MetricUnit {
    /// A value of this unit as shown: millicores as `205m`, bytes as whole MiB rounded up
    /// (`322 MiB`), bytes per second as `B/s`, counts as is. Integers only (rule A8).
    #[must_use]
    pub fn format(self, value: i64) -> String {
        match self {
            Self::Millicores => format!("{value}m"),
            Self::Bytes => format!("{} MiB", ceil_mib(value)),
            Self::BytesPerSecond => format!("{value} B/s"),
            Self::Count => value.to_string(),
            Self::MilliPerSecond => format!("{value} milli/s"),
            Self::PartsPerMillion => format!("{value} ppm"),
            Self::Milliseconds => format!("{value} ms"),
        }
    }

    /// The power of ten a Prometheus value is multiplied by to reach this unit.
    #[must_use]
    pub fn scale(self) -> u32 {
        match self {
            Self::Millicores | Self::MilliPerSecond => 3,
            Self::PartsPerMillion => 6,
            Self::Bytes | Self::BytesPerSecond | Self::Count | Self::Milliseconds => 0,
        }
    }
}

/// Bytes to MiB, rounded up (a negative value rounds toward zero, as `div_ceil` on its size).
fn ceil_mib(bytes: i64) -> i64 {
    const MIB: i64 = 1024 * 1024;
    let whole = bytes / MIB;
    if bytes % MIB > 0 {
        whole.saturating_add(1)
    } else {
        whole
    }
}

/// What kind of object a query is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MetricScope {
    /// A pod (or a workload, as the sum over its pods).
    Pod,
    /// A node.
    Node,
    /// A `PersistentVolumeClaim`.
    Pvc,
}

/// Who exports the series a query reads. A missing exporter is named to the user
/// ([`MetricsSourceStatus::ExportersMissing`]), never shown as zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Exporter {
    /// The kubelet's cAdvisor endpoint (container CPU, memory, network, disk).
    Cadvisor,
    /// kube-state-metrics (restarts, termination reasons, pods per node).
    KubeStateMetrics,
    /// node-exporter (node CPU, memory and file systems).
    NodeExporter,
    /// The kubelet's own metrics (volume stats).
    Kubelet,
    /// The Istio sidecar's standard request metrics (Wave 38, Traffic). Only the Traffic section
    /// asks for it, so a cluster without a mesh is never reported as missing an exporter.
    IstioProxy,
}

impl Exporter {
    /// The name a user knows it by.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cadvisor => "cAdvisor",
            Self::KubeStateMetrics => "kube-state-metrics",
            Self::NodeExporter => "node-exporter",
            Self::Kubelet => "kubelet",
            Self::IstioProxy => "Istio proxy",
        }
    }
}

/// A named metric query (closed, rule A3). The `PromQL` for each lives in `kubecortex-api`'s
/// `metrics::queries`; nothing else turns a request into `PromQL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MetricQuery {
    /// Container CPU usage (cAdvisor), millicores.
    CpuUsage,
    /// Container memory working set (cAdvisor), bytes.
    MemoryWorkingSet,
    /// Container restarts (kube-state-metrics), count.
    Restarts,
    /// Containers last terminated as `OOMKilled` (kube-state-metrics), count.
    OomKills,
    /// Last termination reason per container (kube-state-metrics); a 0/1 gauge, the reason in
    /// its labels.
    LastTerminatedReason,
    /// Pod network received (cAdvisor), bytes per second.
    NetRx,
    /// Pod network sent (cAdvisor), bytes per second.
    NetTx,
    /// Container file system reads (cAdvisor), bytes per second.
    FsRead,
    /// Container file system writes (cAdvisor), bytes per second.
    FsWrite,
    /// Pod file system reads (cAdvisor), bytes per second, summed over the pod's containers by
    /// the query itself (the pod tab's "Filesystem I/O", Wave 17).
    PodFsRead,
    /// Pod file system writes (cAdvisor), bytes per second, summed over the pod's containers by
    /// the query itself.
    PodFsWrite,
    /// The owner kube-state-metrics records for each pod (`kube_pod_owner`), a 0/1 gauge with
    /// the owner in its labels. Workload charts join on it (owner decision 21); probed, not drawn.
    PodOwners,
    /// Node CPU in use (node-exporter), millicores.
    CpuUsed,
    /// Node memory available (node-exporter), bytes.
    MemAvailable,
    /// Node file system free (node-exporter), bytes.
    FsFree,
    /// Pods on a node (kube-state-metrics), count.
    PodCount,
    /// Volume bytes used (kubelet volume stats), bytes.
    VolumeUsedBytes,
    /// Volume capacity (kubelet volume stats), bytes.
    VolumeCapacityBytes,
    /// A workload's requests per second as its pods' Istio proxies count them (Wave 38). Asked
    /// only for workloads, by the Traffic section.
    TrafficRequests,
    /// The share of those requests answered with a 5xx status (Wave 38), parts per million.
    TrafficErrors,
    /// The median request latency, milliseconds (Wave 38).
    LatencyP50,
    /// The 95th percentile request latency, milliseconds (Wave 38).
    LatencyP95,
    /// The share of CPU periods a workload's containers were throttled in (cAdvisor, Wave 38),
    /// parts per million.
    CpuThrottled,
}

impl MetricQuery {
    /// Every query, in declaration order.
    pub const ALL: [Self; 23] = [
        Self::CpuUsage,
        Self::MemoryWorkingSet,
        Self::Restarts,
        Self::OomKills,
        Self::LastTerminatedReason,
        Self::NetRx,
        Self::NetTx,
        Self::FsRead,
        Self::FsWrite,
        Self::CpuUsed,
        Self::MemAvailable,
        Self::FsFree,
        Self::PodCount,
        Self::VolumeUsedBytes,
        Self::VolumeCapacityBytes,
        Self::PodFsRead,
        Self::PodFsWrite,
        Self::PodOwners,
        Self::TrafficRequests,
        Self::TrafficErrors,
        Self::LatencyP50,
        Self::LatencyP95,
        Self::CpuThrottled,
    ];

    /// The stable name used by tools and settings.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::CpuUsage => "cpu_usage",
            Self::MemoryWorkingSet => "memory_working_set",
            Self::Restarts => "restarts",
            Self::OomKills => "oom_kills",
            Self::LastTerminatedReason => "last_terminated_reason",
            Self::NetRx => "net_rx",
            Self::NetTx => "net_tx",
            Self::FsRead => "fs_read",
            Self::FsWrite => "fs_write",
            Self::PodFsRead => "pod_fs_read",
            Self::PodFsWrite => "pod_fs_write",
            Self::PodOwners => "pod_owners",
            Self::CpuUsed => "node_cpu_used",
            Self::MemAvailable => "node_mem_available",
            Self::FsFree => "node_fs_free",
            Self::PodCount => "node_pod_count",
            Self::VolumeUsedBytes => "volume_used_bytes",
            Self::VolumeCapacityBytes => "volume_capacity_bytes",
            Self::TrafficRequests => "traffic_requests",
            Self::TrafficErrors => "traffic_errors",
            Self::LatencyP50 => "latency_p50",
            Self::LatencyP95 => "latency_p95",
            Self::CpuThrottled => "cpu_throttled",
        }
    }

    /// The query named `wire`, if there is one. Unknown names are `None`, never the nearest match.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|q| q.wire() == wire)
    }

    /// The unit of its values.
    #[must_use]
    pub fn unit(self) -> MetricUnit {
        match self {
            Self::CpuUsage | Self::CpuUsed => MetricUnit::Millicores,
            Self::MemoryWorkingSet
            | Self::MemAvailable
            | Self::FsFree
            | Self::VolumeUsedBytes
            | Self::VolumeCapacityBytes => MetricUnit::Bytes,
            Self::NetRx
            | Self::NetTx
            | Self::FsRead
            | Self::FsWrite
            | Self::PodFsRead
            | Self::PodFsWrite => MetricUnit::BytesPerSecond,
            Self::Restarts
            | Self::OomKills
            | Self::LastTerminatedReason
            | Self::PodCount
            | Self::PodOwners => MetricUnit::Count,
            Self::TrafficRequests => MetricUnit::MilliPerSecond,
            Self::TrafficErrors | Self::CpuThrottled => MetricUnit::PartsPerMillion,
            Self::LatencyP50 | Self::LatencyP95 => MetricUnit::Milliseconds,
        }
    }

    /// How its values are shown (Wave 17): MiB and GiB in the direction that never shows more
    /// room than there is (owner decision 25), bytes per second as KiB/s.
    #[must_use]
    pub fn shown(self) -> ShownUnit {
        match self {
            Self::CpuUsage | Self::CpuUsed => ShownUnit::Millicores,
            Self::MemoryWorkingSet => ShownUnit::MibUp,
            Self::MemAvailable => ShownUnit::MibDown,
            Self::FsFree | Self::VolumeCapacityBytes => ShownUnit::GibTenthsDown,
            Self::VolumeUsedBytes => ShownUnit::GibTenthsUp,
            Self::NetRx
            | Self::NetTx
            | Self::FsRead
            | Self::FsWrite
            | Self::PodFsRead
            | Self::PodFsWrite => ShownUnit::KibPerSecond,
            Self::Restarts
            | Self::OomKills
            | Self::LastTerminatedReason
            | Self::PodCount
            | Self::PodOwners => ShownUnit::Count,
            Self::TrafficRequests => ShownUnit::PerSecond,
            Self::TrafficErrors | Self::CpuThrottled => ShownUnit::Percent,
            Self::LatencyP50 | Self::LatencyP95 => ShownUnit::Latency,
        }
    }

    /// The kind of object it is about.
    #[must_use]
    pub fn scope(self) -> MetricScope {
        match self {
            Self::CpuUsage
            | Self::MemoryWorkingSet
            | Self::Restarts
            | Self::OomKills
            | Self::LastTerminatedReason
            | Self::NetRx
            | Self::NetTx
            | Self::FsRead
            | Self::FsWrite
            | Self::PodFsRead
            | Self::PodFsWrite
            | Self::PodOwners
            | Self::TrafficRequests
            | Self::TrafficErrors
            | Self::LatencyP50
            | Self::LatencyP95
            | Self::CpuThrottled => MetricScope::Pod,
            Self::CpuUsed | Self::MemAvailable | Self::FsFree | Self::PodCount => MetricScope::Node,
            Self::VolumeUsedBytes | Self::VolumeCapacityBytes => MetricScope::Pvc,
        }
    }

    /// Who exports the series it reads.
    #[must_use]
    pub fn exporter(self) -> Exporter {
        match self {
            Self::CpuUsage
            | Self::MemoryWorkingSet
            | Self::NetRx
            | Self::NetTx
            | Self::FsRead
            | Self::FsWrite
            | Self::PodFsRead
            | Self::PodFsWrite
            | Self::CpuThrottled => Exporter::Cadvisor,
            Self::Restarts
            | Self::OomKills
            | Self::LastTerminatedReason
            | Self::PodCount
            | Self::PodOwners => Exporter::KubeStateMetrics,
            Self::CpuUsed | Self::MemAvailable | Self::FsFree => Exporter::NodeExporter,
            Self::VolumeUsedBytes | Self::VolumeCapacityBytes => Exporter::Kubelet,
            Self::TrafficRequests | Self::TrafficErrors | Self::LatencyP50 | Self::LatencyP95 => {
                Exporter::IstioProxy
            }
        }
    }
}

/// The kind of object kube-state-metrics names as a pod's owner (`owner_kind` of
/// `kube_pod_owner`) for a workload's pods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PodOwnerKind {
    /// A Deployment's pods are owned by its `ReplicaSet`s.
    ReplicaSet,
    /// A `StatefulSet` owns its pods.
    StatefulSet,
    /// A `DaemonSet` owns its pods.
    DaemonSet,
}

impl PodOwnerKind {
    /// The kind as Kubernetes writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReplicaSet => "ReplicaSet",
            Self::StatefulSet => "StatefulSet",
            Self::DaemonSet => "DaemonSet",
        }
    }
}

/// A workload with its pods' owners resolved through the API's owner references (owner decision
/// 21): for a Deployment, every `ReplicaSet` it controls; for a `StatefulSet` or `DaemonSet`, the
/// workload itself. Never resolved by matching names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkloadOwners {
    /// The workload.
    pub workload: ObjectRef,
    /// What owns its pods.
    pub owner_kind: PodOwnerKind,
    /// The owners' names, sorted. Never empty in a query (an empty set is refused, not sent).
    pub owners: Vec<String>,
}

/// What a metric is asked about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetricTarget {
    /// One pod.
    Pod(ObjectRef),
    /// A workload whose owners are not resolved yet: refused by the query table (pods are never
    /// matched by name). Resolve it into [`MetricTarget::WorkloadPods`] first.
    Workload(ObjectRef),
    /// A workload's pods, one series per pod, joined through `kube_pod_owner`.
    WorkloadPods(WorkloadOwners),
    /// A workload's own total over every pod `kube_pod_owner` attributes to it, drawn or not:
    /// the chart header's "workload total", never a sum of drawn lines (owner decision 21).
    WorkloadTotal(WorkloadOwners),
    /// One node, by name.
    Node(String),
    /// One `PersistentVolumeClaim`.
    Pvc(ObjectRef),
}

impl MetricTarget {
    /// The scope a query must have to be asked about this target.
    #[must_use]
    pub fn scope(&self) -> MetricScope {
        match self {
            Self::Pod(_) | Self::Workload(_) | Self::WorkloadPods(_) | Self::WorkloadTotal(_) => {
                MetricScope::Pod
            }
            Self::Node(_) => MetricScope::Node,
            Self::Pvc(_) => MetricScope::Pvc,
        }
    }
}

/// The time ranges a chart offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MetricRange {
    /// 15 minutes.
    Minutes15,
    /// 1 hour.
    Hour1,
    /// 6 hours.
    Hours6,
    /// 24 hours.
    Day1,
    /// 7 days.
    Days7,
}

/// The finest step a range query asks for, in seconds.
pub const MIN_STEP_SECONDS: u64 = 15;
/// The most points one series of a range query has.
pub const MAX_POINTS: u64 = 250;
/// The most series one chart draws; more is a partial answer naming the dropped ones. The ones
/// drawn are those with the highest peak in the range (owner decision 2026-12-01), and no sum over
/// the drawn series is ever shown as a total.
pub const MAX_SERIES: usize = 8;
/// The steps a range query may use, in seconds, shortest first (owner decision 2026-12-01):
/// 15 s, 30 s, 1 m, 90 s, 2 m, 5 m, 6 m, 10 m, 15 m, 30 m, 40 m, 1 h.
pub const STEP_LADDER: [u64; 12] = [15, 30, 60, 90, 120, 300, 360, 600, 900, 1800, 2400, 3600];

impl MetricRange {
    /// Every range, shortest first.
    pub const ALL: [Self; 5] = [
        Self::Minutes15,
        Self::Hour1,
        Self::Hours6,
        Self::Day1,
        Self::Days7,
    ];

    /// Its length in seconds.
    #[must_use]
    pub fn seconds(self) -> u64 {
        match self {
            Self::Minutes15 => 15 * 60,
            Self::Hour1 => 3600,
            Self::Hours6 => 6 * 3600,
            Self::Day1 => 24 * 3600,
            Self::Days7 => 7 * 24 * 3600,
        }
    }

    /// `max(15 s, ceil(range / 250))` rounded up to the next value of [`STEP_LADDER`], so a
    /// range never has more than 250 points. Past the ladder's top (no range here is) the raw
    /// value is used, which still keeps the point limit.
    #[must_use]
    pub fn step_seconds(self) -> u64 {
        let raw = MIN_STEP_SECONDS.max(self.seconds().div_ceil(MAX_POINTS));
        STEP_LADDER
            .into_iter()
            .find(|&step| step >= raw)
            .unwrap_or(raw)
    }

    /// `now` rounded down to a whole step, so the same range asked twice within a step is the
    /// same query.
    #[must_use]
    pub fn aligned_end(self, now_unix_seconds: u64) -> u64 {
        let step = self.step_seconds();
        now_unix_seconds - now_unix_seconds % step
    }
}

/// One point of a series. Gaps are left out, never filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MetricPoint {
    /// When, in Unix milliseconds (Prometheus timestamps carry up to three decimals).
    pub at_millis: i64,
    /// The value in the series' unit, rounded up.
    pub value: i64,
}

/// One series of a metric answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricSeries {
    /// The labels that identify it, sorted.
    pub labels: BTreeMap<String, String>,
    /// The unit of `points`.
    pub unit: MetricUnit,
    /// Points, oldest first.
    pub points: Vec<MetricPoint>,
}

/// What a partial metric answer is missing (rule A1). Each turns into one `missing` line of
/// `ResultScope::Partial`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MetricGap {
    /// Samples that were `NaN` or infinite, left out of the series.
    NonFiniteSamples {
        /// The series, as `{label="value",...}`.
        series: String,
        /// How many.
        count: u32,
    },
    /// Samples whose value or time could not be read, left out.
    UnreadableSamples {
        /// The series, as `{label="value",...}`.
        series: String,
        /// How many.
        count: u32,
    },
    /// Series beyond [`MAX_SERIES`], those with the lowest peaks, not drawn (owner decision
    /// 2026-12-01).
    SeriesDropped {
        /// The dropped series, sorted.
        series: Vec<String>,
    },
    /// The source has no data before this time (retention).
    NoDataBefore {
        /// Unix milliseconds.
        at_millis: i64,
    },
    /// A warning Prometheus returned with its answer ("errors that do not inhibit the request").
    Warning(String),
}

impl MetricGap {
    /// The line shown for it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::NonFiniteSamples { series, count } => {
                format!("{count} samples of {series} were not finite (NaN or infinite)")
            }
            Self::UnreadableSamples { series, count } => {
                format!("{count} samples of {series} could not be read")
            }
            Self::SeriesDropped { series } => format!(
                "{} series beyond {MAX_SERIES} not shown: {}",
                series.len(),
                series.join(", ")
            ),
            Self::NoDataBefore { at_millis } => {
                format!("no data before {at_millis} ms (Unix time)")
            }
            Self::Warning(text) => format!("Prometheus warned: {text}"),
        }
    }
}

/// Which Prometheus-compatible server answers. A hint only: all serve the same query API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PrometheusFlavour {
    /// Prometheus itself.
    Prometheus,
    /// The Thanos query layer.
    Thanos,
    /// The Mimir query frontend.
    Mimir,
    /// `VictoriaMetrics` (single or `vmselect`).
    VictoriaMetrics,
}

/// How KubeCortex AI reaches an in-cluster Prometheus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum MetricsTransport {
    /// The API server's service proxy (`/api/v1/namespaces/<ns>/services/<svc>:<port>/proxy/`).
    /// Needs the control plane to reach the pod network.
    #[default]
    ServiceProxy,
    /// A port-forward (API server to kubelet to pod), which works where the control plane cannot
    /// reach the pod network. Only used after the user chose it (owner decision 2026-12-01).
    PortForward,
    /// An address the user typed (`PrometheusEndpoint::external` says which). Not through the
    /// cluster at all.
    External,
}

/// A Service that looks like it serves the Prometheus query API.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PrometheusCandidate {
    /// Its namespace.
    pub namespace: String,
    /// The Service's name.
    pub service: String,
    /// The Service port asked on.
    pub port: u16,
    /// What it looks like.
    pub flavour: PrometheusFlavour,
}

/// An in-cluster Prometheus and how it is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrometheusEndpoint {
    /// Its namespace.
    pub namespace: String,
    /// The Service's name.
    pub service: String,
    /// The Service port.
    pub port: u16,
    /// What it looks like.
    pub flavour: PrometheusFlavour,
    /// How it is reached.
    pub transport: MetricsTransport,
    /// The address, for [`MetricsTransport::External`]; then `namespace` and `service` are empty
    /// and `port` is 0. `None` for an in-cluster Service.
    #[serde(default)]
    pub external: Option<ExternalPrometheus>,
}

/// Where a figure came from. Every figure on screen is labelled with it; sources are never merged
/// or averaged (owner decision 2026-12-01).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetricSource {
    /// `metrics.k8s.io` (metrics-server): "now" figures only.
    MetricsServer,
    /// An in-cluster Prometheus.
    Prometheus(PrometheusEndpoint),
}

/// Whether the account may port-forward to the Prometheus pod, from a `SelfSubjectAccessReview`
/// for `pods/portforward` in its namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortForwardAccess {
    /// The review said allowed.
    Allowed,
    /// The review said denied.
    Denied,
    /// Not asked, or the review itself failed: never treated as allowed.
    NotChecked,
}

/// The state of a context's metrics source (rule A1: each failure is its own state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetricsSourceStatus {
    /// Not looked for yet (detection runs when a metrics screen first opens).
    NotChecked,
    /// Looked for, and no Service looked like a query API.
    NoneFound,
    /// Services that look like a query API were found; the user picks or confirms one. Never
    /// empty: no candidates is [`MetricsSourceStatus::NoneFound`].
    Detected {
        /// The candidates, sorted.
        candidates: Vec<PrometheusCandidate>,
    },
    /// The user configured one; not asked yet (the UI gives it its own card).
    Configured(PrometheusEndpoint),
    /// It answers queries.
    Reachable {
        /// What answered.
        flavour: PrometheusFlavour,
        /// Its version, when it says.
        version: Option<String>,
    },
    /// RBAC: the user may not use `services/proxy` there.
    ProxyForbidden {
        /// The API server's message.
        detail: String,
        /// Whether the account may use `pods/portforward` there (a `SelfSubjectAccessReview`).
        port_forward: PortForwardAccess,
    },
    /// An auth proxy in front of Prometheus (kube-rbac-proxy, oauth2-proxy) refused the caller:
    /// a 401 or 403 that did not come from the API server.
    BackendAuthRefused {
        /// The HTTP status (401 or 403).
        status: u16,
    },
    /// The API server answered but could not reach the Prometheus pod (control plane not on the
    /// pod network, a firewall or security group). A port-forward can work here.
    ControlPlaneCannotReach {
        /// The API server's message.
        detail: String,
        /// Whether the account may use `pods/portforward` there (a `SelfSubjectAccessReview`).
        port_forward: PortForwardAccess,
    },
    /// Nothing came back through the API server's service proxy within KubeCortex AI's own limit, so the
    /// API server had not said why yet (on EKS with Calico its dial error comes after about 30 s).
    /// A control plane that cannot reach the pod and a slow Prometheus look the same here; the
    /// state claims neither. A port-forward can work when the control plane is the problem.
    NoAnswerThroughProxy {
        /// How long KubeCortex AI waited, in seconds (the query limit).
        seconds: u64,
        /// Whether the account may use `pods/portforward` there (a `SelfSubjectAccessReview`).
        port_forward: PortForwardAccess,
    },
    /// Not reachable for another reason (no ready endpoints, connection to the API server failed).
    Unreachable {
        /// Which of the causes the UI draws apart (phase 1).
        cause: UnreachableCause,
        /// What failed.
        detail: String,
    },
    /// It answers, but series the queries need are absent.
    ExportersMissing {
        /// The exporters whose series are missing, sorted.
        which: Vec<Exporter>,
    },
    /// An External URL could not be used (Wave 36). Never `Reachable`'s absence guessed at.
    ExternalFailed(ExternalFailure),
    /// Turned off for this context.
    Off,
}

impl MetricsSourceStatus {
    /// The state after detection: `NoneFound` for no candidates, otherwise `Detected` with the
    /// candidates sorted (rule A7). The only way detection builds a status, so `Detected` is never
    /// empty.
    #[must_use]
    pub fn from_discovery(mut candidates: Vec<PrometheusCandidate>) -> Self {
        if candidates.is_empty() {
            return Self::NoneFound;
        }
        candidates.sort();
        Self::Detected { candidates }
    }

    /// Whether the one-click "Use port-forward instead" is offered (owner decisions 2026-12-01:
    /// asked, never automatic): when the control plane cannot reach the pod, the proxy gave no
    /// answer in time, or the proxy is forbidden, and only when a `SelfSubjectAccessReview` said `pods/portforward` is allowed.
    #[must_use]
    pub fn offers_port_forward(&self) -> bool {
        match self {
            Self::ControlPlaneCannotReach { port_forward, .. }
            | Self::NoAnswerThroughProxy { port_forward, .. }
            | Self::ProxyForbidden { port_forward, .. } => match port_forward {
                PortForwardAccess::Allowed => true,
                PortForwardAccess::Denied | PortForwardAccess::NotChecked => false,
            },
            Self::NotChecked
            | Self::NoneFound
            | Self::Detected { .. }
            | Self::Configured(_)
            | Self::Reachable { .. }
            | Self::BackendAuthRefused { .. }
            | Self::Unreachable { .. }
            | Self::ExportersMissing { .. }
            | Self::ExternalFailed(_)
            | Self::Off => false,
        }
    }
}

/// The per-context metrics source setting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MetricsSource {
    /// Look for an in-cluster Prometheus when a metrics screen first opens.
    #[default]
    Auto,
    /// This Service, reached this way. The user's one-click port-forward choice is stored here
    /// (`transport: PortForward`) and kept for the context.
    InCluster {
        /// Its namespace.
        namespace: String,
        /// The Service's name.
        service: String,
        /// The Service port.
        port: u16,
        /// How it is reached.
        transport: MetricsTransport,
    },
    /// An address the user typed (Wave 36).
    External(ExternalPrometheus),
    /// No Prometheus for this context: metrics-server figures only.
    Off,
}

impl MetricsSource {
    /// The Service it names, reached as it says, with `flavour` (which the setting does not
    /// store); `None` for Auto and Off.
    #[must_use]
    pub fn endpoint(&self, flavour: PrometheusFlavour) -> Option<PrometheusEndpoint> {
        match self {
            Self::InCluster {
                namespace,
                service,
                port,
                transport,
            } => Some(PrometheusEndpoint {
                namespace: namespace.clone(),
                service: service.clone(),
                port: *port,
                flavour,
                transport: *transport,
                external: None,
            }),
            Self::External(external) => Some(PrometheusEndpoint {
                namespace: String::new(),
                service: String::new(),
                port: 0,
                flavour,
                transport: MetricsTransport::External,
                external: Some(external.clone()),
            }),
            Self::Auto | Self::Off => None,
        }
    }

    /// The setting after the user picked `candidate` (always through the API server proxy
    /// first; port-forward is only ever the user's later click).
    #[must_use]
    pub fn use_candidate(candidate: &PrometheusCandidate) -> Self {
        Self::InCluster {
            namespace: candidate.namespace.clone(),
            service: candidate.service.clone(),
            port: candidate.port,
            transport: MetricsTransport::ServiceProxy,
        }
    }

    /// The setting after the user clicked "Use a port-forward instead" for `endpoint`: the same
    /// Service, reached by port-forward from now on.
    #[must_use]
    pub fn choose_port_forward(endpoint: &PrometheusEndpoint) -> Self {
        Self::InCluster {
            namespace: endpoint.namespace.clone(),
            service: endpoint.service.clone(),
            port: endpoint.port,
            transport: MetricsTransport::PortForward,
        }
    }
}

#[cfg(test)]
mod tests;
