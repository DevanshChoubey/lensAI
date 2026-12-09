//! What the Metrics source pane and the pod Metrics tab are drawn from (Wave 16 phase 1): the
//! source's status plus the facts each card shows, built by `kubecortex-api` (rule C5).

use super::{
    Exporter, MetricsSource, MetricsSourceStatus, PrometheusCandidate, PrometheusEndpoint,
};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Why a source is [`MetricsSourceStatus::Unreachable`]: the cases the UI draws as separate
/// cards (closed, rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UnreachableCause {
    /// The Service has no ready endpoints (the Prometheus pod is not ready).
    NoEndpoints,
    /// The Service does not exist.
    ServiceNotFound,
    /// Something answered, but not the Prometheus API (a wrong Service or port).
    NotPrometheus,
    /// Anything else: an unexpected answer, or the API server could not be reached.
    Other,
}

/// A pod KubeCortex AI stopped forwarding to, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplacedPod {
    /// The pod that restarted or moved.
    pub previous: String,
    /// When KubeCortex AI moved to the new pod.
    pub at: SystemTime,
}

/// The pod a port-forward goes to. When the pod restarts or moves, KubeCortex AI reconnects to another
/// ready pod behind the same Service on its own and says so (owner answer 2, 2026-12-01); the
/// transport itself never changes without the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedPod {
    /// The pod forwarded to now.
    pub pod: String,
    /// The pod it replaced, when KubeCortex AI reconnected on its own.
    pub replaced: Option<ReplacedPod>,
}

/// One exporter row of a check: the metric probed for it and whether it has series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExporterCheck {
    /// The exporter.
    pub exporter: Exporter,
    /// The metric probed.
    pub metric: String,
    /// Whether the metric has series the charts can use.
    pub scraped: bool,
    /// Not usable though it has this many series: none says which node it is about.
    #[serde(default)]
    pub unplaced: Option<u64>,
}

/// One context's metrics source as the UI draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsSourceView {
    /// The saved setting.
    pub setting: MetricsSource,
    /// The status.
    pub status: MetricsSourceStatus,
    /// The Service checked or in use, when there is one.
    pub endpoint: Option<PrometheusEndpoint>,
    /// The candidates of the last detection (also inside `Detected`; kept when the user goes on
    /// to pick one).
    pub candidates: Vec<PrometheusCandidate>,
    /// A detection or check is running.
    pub checking: bool,
    /// When the status was last worked out (the injected clock).
    pub checked_at: Option<SystemTime>,
    /// What the exporter probe found, when it ran.
    pub exporters: Vec<ExporterCheck>,
    /// The pod a port-forward goes to, when the transport is a port-forward and one was opened.
    pub forwarded: Option<ForwardedPod>,
    /// Why the user chose port-forward, when chosen in this session: the failure it followed.
    pub port_forward_why: Option<String>,
    /// Why detection could not look (listing Services forbidden or failed): never shown as "none
    /// found" (rule A1).
    pub discover_error: Option<String>,
}

impl MetricsSourceView {
    /// A context whose metrics screens have not been opened: `NotChecked`, or `Off` when the
    /// setting is Off, or `Configured` when the user set a Service.
    #[must_use]
    pub fn unchecked(setting: MetricsSource) -> Self {
        let endpoint = setting.endpoint(super::PrometheusFlavour::Prometheus);
        let status = match (&setting, &endpoint) {
            (MetricsSource::Off, _) => MetricsSourceStatus::Off,
            (MetricsSource::InCluster { .. } | MetricsSource::External(_), Some(e)) => {
                MetricsSourceStatus::Configured(e.clone())
            }
            (
                MetricsSource::Auto | MetricsSource::InCluster { .. } | MetricsSource::External(_),
                _,
            ) => MetricsSourceStatus::NotChecked,
        };
        Self {
            setting,
            status,
            endpoint,
            candidates: Vec::new(),
            checking: false,
            checked_at: None,
            exporters: Vec::new(),
            forwarded: None,
            port_forward_why: None,
            discover_error: None,
        }
    }

    /// Whether history may be asked for: the source answered (missing exporters only make some
    /// charts `Unsupported`).
    #[must_use]
    pub fn can_query(&self) -> bool {
        match self.status {
            MetricsSourceStatus::Reachable { .. }
            | MetricsSourceStatus::ExportersMissing { .. } => self.endpoint.is_some(),
            MetricsSourceStatus::NotChecked
            | MetricsSourceStatus::NoneFound
            | MetricsSourceStatus::Detected { .. }
            | MetricsSourceStatus::Configured(_)
            | MetricsSourceStatus::ProxyForbidden { .. }
            | MetricsSourceStatus::BackendAuthRefused { .. }
            | MetricsSourceStatus::ControlPlaneCannotReach { .. }
            | MetricsSourceStatus::NoAnswerThroughProxy { .. }
            | MetricsSourceStatus::Unreachable { .. }
            | MetricsSourceStatus::ExternalFailed(_)
            | MetricsSourceStatus::Off => false,
        }
    }
}
