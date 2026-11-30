//! The fixture's in-cluster Prometheus and metrics-server "now" (Wave 16 phase 1): one scripted
//! answer per transport, so the app's tests and `--demo` can show every source state. Fictional
//! only (rule E7). Range answers go through the real parser and conversion
//! (`lensai_kube::prometheus::parse_range`, `metrics::convert_range_with_dropped`), so the
//! fixture never decides which series are drawn.

use super::io::snapshot;
use super::{Scenario, fixture_epoch};
use crate::metrics::{
    ProbeVerdict, RangeReply, SourceCheck, convert_range_with_dropped, probe_verdict,
};
use lensai_core::{
    ContextId, ForwardedPod, MetricQuery, MetricRange, MetricScope, MetricTarget, MetricUnit,
    MetricsSourceStatus, MetricsTransport, ObjectRef, PodUsage, PortForwardAccess,
    PrometheusCandidate, PrometheusEndpoint, QueryError, QueryErrorKind, QueryResult, Target,
    UnreachableCause,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, UNIX_EPOCH};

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
    /// The `container` label.
    pub container: String,
    /// The level, in the query's lensAI unit (for counts: the count now).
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
            base,
            swing,
            since_ago: None,
            gaps_ago: Vec::new(),
            bumps_ago: Vec::new(),
        }
    }

    /// The value at `ago` seconds before now, or `None` when there is no sample.
    fn at(&self, ago: u64, at: u64) -> Option<i64> {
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
            MetricUnit::Millicores | MetricUnit::Bytes | MetricUnit::BytesPerSecond => {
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
}

fn target(context: &ContextId, namespace: Option<&str>, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: kind.to_owned(),
        name: None,
    }
}

fn not_scripted<T>() -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: "no Prometheus in this fixture context".to_owned(),
    }
}

fn pod_only<T>() -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: "phase 1 draws pod charts only; node and volume charts are a later step".to_owned(),
    }
}

fn answer_for(prom: &PromScenario, transport: MetricsTransport) -> &PromAnswer {
    match transport {
        MetricsTransport::ServiceProxy => &prom.proxy,
        MetricsTransport::PortForward => &prom.forward,
    }
}

fn forwarded(prom: &PromScenario, transport: MetricsTransport) -> Option<ForwardedPod> {
    match transport {
        MetricsTransport::ServiceProxy => None,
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
    let answer = answer_for(prom, endpoint.transport);
    snapshot(SourceCheck {
        status: status_of(prom, answer, endpoint),
        forwarded: forwarded(prom, endpoint.transport),
    })
}

/// A query through a transport that does not answer fails as the check said.
fn refused<T>(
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

/// The probe.
pub(super) fn probe(
    scenario: &Scenario,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
    queries: &[MetricQuery],
) -> QueryResult<ProbeVerdict> {
    let Some(prom) = &scenario.prometheus else {
        return not_scripted();
    };
    if queries.iter().any(|q| q.scope() != MetricScope::Pod) {
        return pod_only();
    }
    if let Some(refusal) = refused(prom, context, endpoint) {
        return refusal;
    }
    let present: BTreeSet<String> = queries
        .iter()
        .filter(|q| !prom.missing.contains(q))
        .map(|q| crate::metrics::required_series(*q).metric.to_owned())
        .collect();
    snapshot(probe_verdict(queries, &present))
}

/// A value in the query's unit as Prometheus writes it (cores for millicores).
fn prom_text(unit: MetricUnit, value: i64) -> String {
    match unit {
        MetricUnit::Millicores => {
            let sign = if value < 0 { "-" } else { "" };
            let abs = value.unsigned_abs();
            format!("{sign}{}.{:03}", abs / 1000, abs % 1000)
        }
        MetricUnit::Bytes | MetricUnit::BytesPerSecond | MetricUnit::Count => value.to_string(),
    }
}

/// The range answer for one pod.
pub(super) fn query_range(
    scenario: &Scenario,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
    query: MetricQuery,
    metric_target: &MetricTarget,
    range: MetricRange,
) -> QueryResult<RangeReply> {
    let Some(prom) = &scenario.prometheus else {
        return not_scripted();
    };
    let MetricTarget::Pod(pod) = metric_target else {
        return pod_only();
    };
    if let Some(refusal) = refused(prom, context, endpoint) {
        return refusal;
    }
    let step = range.step_seconds();
    let now = fixture_epoch()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let end = range.aligned_end(now);
    let start = end.saturating_sub(range.seconds());
    let count = range.seconds() / step + 1;
    let key = (pod.namespace.clone().unwrap_or_default(), pod.name.clone());
    let wanted = if prom.missing.contains(&query) {
        Vec::new()
    } else {
        prom.series.get(&key).map_or_else(Vec::new, |all| {
            all.iter().filter(|s| s.query == query).collect::<Vec<_>>()
        })
    };
    let result: Vec<Value> = wanted
        .iter()
        .map(|s| {
            let values: Vec<Value> = (0..count)
                .filter_map(|i| {
                    let at = start + i * step;
                    s.at(end - at, at)
                        .map(|v| json!([at, prom_text(query.unit(), v)]))
                })
                .collect();
            json!({"metric": {"container": s.container, "namespace": key.0, "pod": key.1}, "values": values})
        })
        .collect();
    let body = json!({"status": "success", "data": {"resultType": "matrix", "result": result}});
    match lensai_kube::prometheus::parse_range(&body) {
        Ok(parsed) => {
            let (answer, dropped) = convert_range_with_dropped(query, &parsed);
            snapshot(RangeReply {
                start_seconds: start,
                end_seconds: end,
                step_seconds: step,
                answer,
                dropped,
                forwarded: forwarded(prom, endpoint.transport),
            })
        }
        Err(error) => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(context, Some(&endpoint.namespace), "Prometheus"),
            message: error.to_string(),
        }),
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
