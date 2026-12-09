//! The fixture's in-cluster Prometheus and metrics-server "now" (Wave 16 phase 1): one scripted
//! answer per transport, so the app's tests and `--demo` can show every source state. Fictional
//! only (rule E7). Range answers go through the real parser and conversion
//! (`kubecortex_kube::prometheus::parse_range`, `metrics::convert_range_with_dropped`), so the
//! fixture never decides which series are drawn.

use super::io::snapshot;
use super::{Scenario, fixture_epoch};
use crate::metrics::{
    ProbeVerdict, SourceCheck, present_counts, present_names, probe_promql, probe_verdict,
    probe_verdict_counted, required_series, second_probe,
};
use kubecortex_core::{
    ContextId, ForwardedPod, MetricQuery, MetricUnit, MetricsSourceStatus, MetricsTransport,
    ObjectRef, PodOwnerKind, PodUsage, PortForwardAccess, PrometheusCandidate, PrometheusEndpoint,
    PvcFacts, QueryError, QueryErrorKind, QueryResult, Target, UnreachableCause,
    WorkloadResolution,
};
use kubecortex_kube::prometheus::QUERY_TIMEOUT;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How one transport to the fixture's Prometheus answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromAnswer {
    /// It answers, with this version.
    Reachable {
        /// What buildinfo says.
        version: Option<String>,
    },
    /// The API server refuses `services/proxy` (403) with this message.
    Forbidden(String),
    /// An auth proxy in front of Prometheus refuses (401 or 403).
    AuthRefused(u16),
    /// The control plane cannot reach the pod; the API server's message.
    CannotReach(String),
    /// Nothing comes back through the API server proxy within KubeCortex AI's query limit (a control
    /// plane that cannot reach the pod, or a slow Prometheus).
    NoAnswer,
    /// Something answers on the port, but not Prometheus (a 404 HTML page).
    NotPrometheus(String),
    /// The Service has no ready endpoints; the API server's message.
    NoEndpoints(String),
    /// The Service does not exist; the API server's message.
    ServiceNotFound(String),
    /// Any other failure; the message as reported.
    Other(String),
}

/// One container's series in the fixture, worked out per sample time so every range shows the
/// same history: a level with a fixed wobble, starting `since_ago` seconds before the fixture's
/// now, with missing runs. For counts (restarts) the value is `base` minus the bumps still ahead
/// of the sample time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureSeries {
    /// The query it answers.
    pub query: MetricQuery,
    /// The value of its naming label (`key`).
    pub container: String,
    /// The naming label: `container` (the default), `interface`, `mountpoint`, or empty for a
    /// whole-object series with no label.
    pub key: &'static str,
    /// The level, in the query's KubeCortex AI unit (for counts: the count now).
    pub base: i64,
    /// The most a value rises above the level (not used for counts).
    pub swing: i64,
    /// Seconds before now the series starts; `None` is older than any range.
    pub since_ago: Option<u64>,
    /// Missing runs as `(from, to)` seconds before now, `from > to`; samples inside are absent.
    pub gaps_ago: Vec<(u64, u64)>,
    /// For counts: seconds before now each increment happened.
    pub bumps_ago: Vec<u64>,
}

impl FixtureSeries {
    /// A series with a level and wobble, present for the whole of any range.
    pub fn level(query: MetricQuery, container: &str, base: i64, swing: i64) -> Self {
        Self {
            query,
            container: container.to_owned(),
            key: "container",
            base,
            swing,
            since_ago: None,
            gaps_ago: Vec::new(),
            bumps_ago: Vec::new(),
        }
    }

    /// A series named by `key` (`interface`, `mountpoint`), or a whole-object series when
    /// `key` is empty, present for the whole of any range.
    pub fn keyed(
        query: MetricQuery,
        key: &'static str,
        value: &str,
        base: i64,
        swing: i64,
    ) -> Self {
        Self {
            key,
            ..Self::level(query, value, base, swing)
        }
    }

    /// The value at `ago` seconds before now, or `None` when there is no sample.
    pub(super) fn at(&self, ago: u64, at: u64) -> Option<i64> {
        if self.since_ago.is_some_and(|since| ago > since) {
            return None;
        }
        if self
            .gaps_ago
            .iter()
            .any(|&(from, to)| ago <= from && ago >= to)
        {
            return None;
        }
        match self.query.unit() {
            MetricUnit::Count => {
                let ahead = self.bumps_ago.iter().filter(|&&b| b < ago).count();
                Some(self.base - i64::try_from(ahead).unwrap_or(i64::MAX))
            }
            MetricUnit::Millicores
            | MetricUnit::Bytes
            | MetricUnit::BytesPerSecond
            | MetricUnit::MilliPerSecond
            | MetricUnit::PartsPerMillion
            | MetricUnit::Milliseconds => {
                let spread = u64::try_from(self.swing.max(0)).unwrap_or(0) + 1;
                let wobble = at.wrapping_mul(2_654_435_761) % (1 << 32) % spread;
                Some(self.base + i64::try_from(wobble).unwrap_or(0))
            }
        }
    }
}

/// A context's Prometheus and metrics-server "now" in the fixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromScenario {
    /// What detection finds: the candidates, or the reason listing Services failed.
    pub candidates: Result<Vec<PrometheusCandidate>, String>,
    /// How the API server proxy answers.
    pub proxy: PromAnswer,
    /// How a port-forward answers.
    pub forward: PromAnswer,
    /// What a `SelfSubjectAccessReview` for `pods/portforward` says.
    pub port_forward: PortForwardAccess,
    /// The pod a port-forward goes to (and the one it replaced).
    pub forwarded: ForwardedPod,
    /// Queries whose series Prometheus does not have (the probe finds them missing).
    pub missing: Vec<MetricQuery>,
    /// The series per pod, by `(namespace, pod)`.
    pub series: BTreeMap<(String, String), Vec<FixtureSeries>>,
    /// metrics-server "now" per pod, by `(namespace, pod)`; the scenario's `metrics` being
    /// `None` means there is no metrics server at all.
    pub usage: BTreeMap<(String, String), (u64, u64)>,
    /// Queries whose series exist without their required labels, with how many (n09: node-exporter
    /// scraped without a `node` label). Their query must also be in `missing`.
    pub unlabelled: Vec<(MetricQuery, u64)>,
    /// The series per node, by node name.
    pub node_series: BTreeMap<String, Vec<FixtureSeries>>,
    /// The Traffic series of a whole workload (its own query, never a sum of its pods'), by
    /// `(namespace, owner name)` of any one of its owners (Wave 38).
    pub traffic_totals: BTreeMap<(String, String), Vec<FixtureSeries>>,
    /// The series per claim, by `(namespace, claim)`.
    pub pvc_series: BTreeMap<(String, String), Vec<FixtureSeries>>,
    /// What `kube_pod_owner` says owns each pod, by `(namespace, pod)`. Workload queries
    /// attribute pods by this alone, never by name.
    pub pod_owner: BTreeMap<(String, String), (PodOwnerKind, String)>,
    /// Each workload's owners and pods as the API resolves them, by `(namespace, name)`.
    pub workloads: BTreeMap<(String, String), WorkloadResolution>,
    /// Each claim's facts from the API, by `(namespace, claim)`.
    pub claims: BTreeMap<(String, String), PvcFacts>,
}

pub(super) fn target(context: &ContextId, namespace: Option<&str>, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: kind.to_owned(),
        name: None,
    }
}

pub(super) fn not_scripted<T>() -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: "no Prometheus in this fixture context".to_owned(),
    }
}

fn answer_for(prom: &PromScenario, transport: MetricsTransport) -> &PromAnswer {
    match transport {
        // An External URL is never scripted here (the callers return `not_scripted` first).
        MetricsTransport::ServiceProxy | MetricsTransport::External => &prom.proxy,
        MetricsTransport::PortForward => &prom.forward,
    }
}

pub(super) fn forwarded(prom: &PromScenario, transport: MetricsTransport) -> Option<ForwardedPod> {
    match transport {
        MetricsTransport::ServiceProxy | MetricsTransport::External => None,
        MetricsTransport::PortForward => Some(prom.forwarded.clone()),
    }
}

/// The status a scripted answer stands for.
fn status_of(
    prom: &PromScenario,
    answer: &PromAnswer,
    endpoint: &PrometheusEndpoint,
) -> MetricsSourceStatus {
    match answer {
        PromAnswer::Reachable { version } => MetricsSourceStatus::Reachable {
            flavour: endpoint.flavour,
            version: version.clone(),
        },
        PromAnswer::Forbidden(detail) => MetricsSourceStatus::ProxyForbidden {
            detail: detail.clone(),
            port_forward: prom.port_forward,
        },
        PromAnswer::AuthRefused(status) => {
            MetricsSourceStatus::BackendAuthRefused { status: *status }
        }
        PromAnswer::CannotReach(detail) => MetricsSourceStatus::ControlPlaneCannotReach {
            detail: detail.clone(),
            port_forward: prom.port_forward,
        },
        PromAnswer::NoAnswer => MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: QUERY_TIMEOUT.as_secs(),
            port_forward: prom.port_forward,
        },
        PromAnswer::NotPrometheus(detail) => MetricsSourceStatus::Unreachable {
            cause: UnreachableCause::NotPrometheus,
            detail: detail.clone(),
        },
        PromAnswer::NoEndpoints(detail) => MetricsSourceStatus::Unreachable {
            cause: UnreachableCause::NoEndpoints,
            detail: format!("no ready endpoints: {detail}"),
        },
        PromAnswer::ServiceNotFound(detail) => MetricsSourceStatus::Unreachable {
            cause: UnreachableCause::ServiceNotFound,
            detail: detail.clone(),
        },
        PromAnswer::Other(detail) => MetricsSourceStatus::Unreachable {
            cause: UnreachableCause::Other,
            detail: detail.clone(),
        },
    }
}

/// Detection.
pub(super) fn discover(
    scenario: &Scenario,
    context: &ContextId,
) -> QueryResult<Vec<PrometheusCandidate>> {
    let Some(prom) = &scenario.prometheus else {
        return not_scripted();
    };
    match &prom.candidates {
        Ok(found) => snapshot(found.clone()),
        Err(reason) => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Forbidden,
            target: target(context, None, "Service"),
            message: reason.clone(),
        }),
    }
}

/// The check of one endpoint.
pub(super) fn check(
    scenario: &Scenario,
    endpoint: &PrometheusEndpoint,
) -> QueryResult<SourceCheck> {
    let Some(prom) = &scenario.prometheus else {
        return not_scripted();
    };
    if endpoint.transport == MetricsTransport::External {
        return not_scripted();
    }
    let answer = answer_for(prom, endpoint.transport);
    snapshot(SourceCheck {
        status: status_of(prom, answer, endpoint),
        forwarded: forwarded(prom, endpoint.transport),
    })
}

/// A query through a transport that does not answer fails as the check said.
pub(super) fn refused<T>(
    prom: &PromScenario,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
) -> Option<QueryResult<T>> {
    let answer = answer_for(prom, endpoint.transport);
    let (kind, message) = match answer {
        PromAnswer::Reachable { .. } => return None,
        PromAnswer::Forbidden(m) => (QueryErrorKind::Forbidden, m.clone()),
        PromAnswer::AuthRefused(s) => (
            QueryErrorKind::Other,
            format!("the service's auth proxy refused the request (HTTP {s})"),
        ),
        PromAnswer::NoAnswer => (
            QueryErrorKind::Other,
            format!(
                "the Prometheus query timed out after {} s",
                QUERY_TIMEOUT.as_secs()
            ),
        ),
        PromAnswer::CannotReach(m)
        | PromAnswer::NotPrometheus(m)
        | PromAnswer::NoEndpoints(m)
        | PromAnswer::ServiceNotFound(m)
        | PromAnswer::Other(m) => (QueryErrorKind::Other, m.clone()),
    };
    Some(QueryResult::Error(QueryError {
        kind,
        target: target(context, Some(&endpoint.namespace), "Prometheus"),
        message,
    }))
}

/// An instant answer as Prometheus writes it: one `{__name__}` sample per counted metric.
fn counted_body(counts: &BTreeMap<&'static str, u64>) -> Value {
    let result: Vec<Value> = counts
        .iter()
        .map(|(name, n)| json!({"metric": {"__name__": name}, "value": [0, n.to_string()]}))
        .collect();
    json!({"status": "success", "data": {"resultType": "vector", "result": result}})
}

fn parse_counted(
    counts: &BTreeMap<&'static str, u64>,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
) -> Result<kubecortex_kube::prometheus::InstantAnswer, Box<QueryError>> {
    kubecortex_kube::prometheus::parse_instant(&counted_body(counts)).map_err(|e| {
        Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: target(context, Some(&endpoint.namespace), "Prometheus"),
            message: e.to_string(),
        })
    })
}

/// The probe, in the same two steps as the kube backend: the count by name with the required
/// labels, then, when a labelled series is missing, the count without them. Both answers go
/// through the real instant parser.
pub(super) fn probe(
    scenario: &Scenario,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
    queries: &[MetricQuery],
) -> QueryResult<ProbeVerdict> {
    let Some(prom) = &scenario.prometheus else {
        return not_scripted();
    };
    if endpoint.transport == MetricsTransport::External {
        return not_scripted();
    }
    if let Some(refusal) = refused(prom, context, endpoint) {
        return refusal;
    }
    if probe_promql(queries).is_none() {
        return snapshot(probe_verdict(queries, &BTreeSet::new()));
    }
    let first: BTreeMap<&'static str, u64> = queries
        .iter()
        .filter(|q| !prom.missing.contains(q))
        .map(|q| (required_series(*q).metric, 1))
        .collect();
    let present = match parse_counted(&first, context, endpoint) {
        Ok(answer) => present_names(&answer),
        Err(error) => return QueryResult::Error(*error),
    };
    let verdict = probe_verdict(queries, &present);
    if second_probe(queries, &verdict).is_none() {
        return snapshot(verdict);
    }
    let second: BTreeMap<&'static str, u64> = prom
        .unlabelled
        .iter()
        .filter(|(q, _)| queries.contains(q))
        .map(|(q, n)| (required_series(*q).metric, *n))
        .collect();
    match parse_counted(&second, context, endpoint) {
        Ok(answer) => snapshot(probe_verdict_counted(
            queries,
            &present,
            &present_counts(&answer),
        )),
        Err(error) => QueryResult::Error(*error),
    }
}

/// A value in the query's unit as Prometheus writes it (cores for millicores).
pub(super) fn prom_text(unit: MetricUnit, value: i64) -> String {
    match unit {
        MetricUnit::Millicores => {
            let sign = if value < 0 { "-" } else { "" };
            let abs = value.unsigned_abs();
            format!("{sign}{}.{:03}", abs / 1000, abs % 1000)
        }
        // Whole units scaled back: 12_400 milli/s is "12.400" requests per second.
        MetricUnit::MilliPerSecond => format!("{}.{:03}", value / 1000, value % 1000),
        MetricUnit::PartsPerMillion => format!("{}.{:06}", value / 1_000_000, value % 1_000_000),
        MetricUnit::Bytes
        | MetricUnit::BytesPerSecond
        | MetricUnit::Count
        | MetricUnit::Milliseconds => value.to_string(),
    }
}

/// metrics-server "now" for one pod.
pub(super) fn usage_now(scenario: &Scenario, pod: &ObjectRef) -> QueryResult<PodUsage> {
    if scenario.metrics.is_none() {
        return QueryResult::Unsupported {
            reason: "no metrics server".to_owned(),
        };
    }
    let key = (pod.namespace.clone().unwrap_or_default(), pod.name.clone());
    let found = scenario
        .prometheus
        .as_ref()
        .and_then(|p| p.usage.get(&key).copied());
    match found {
        Some((cpu_millis, memory_bytes)) => snapshot(PodUsage {
            pod: pod.clone(),
            cpu_millis,
            memory_bytes,
            at: fixture_epoch()
                .checked_sub(Duration::from_secs(20))
                .unwrap_or_else(fixture_epoch),
        }),
        None => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(&pod.context, pod.namespace.as_deref(), "PodMetrics"),
            message: format!("metrics-server has no sample for pod {}", pod.name),
        }),
    }
}
