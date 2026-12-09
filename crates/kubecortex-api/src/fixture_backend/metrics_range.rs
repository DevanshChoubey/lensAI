//! The fixture's range answers (Wave 16 phase 1, Wave 17): pods, nodes, claims and workloads.
//! Each answer is written as Prometheus's JSON and goes through the real parser and conversion
//! (`kubecortex_kube::prometheus::parse_range`, `metrics::convert_range_with_dropped`), so the
//! fixture never decides which series are drawn. Workload answers attribute pods by the scripted
//! `kube_pod_owner` alone (owner decision 21), never by a pod's name. Fictional (rule E7).

use super::io::snapshot;
use super::metrics::{
    FixtureSeries, PromScenario, forwarded, not_scripted, prom_text, refused, target,
};
use super::{Scenario, fixture_epoch};
use crate::metrics::{RangeReply, convert_range_with_dropped};
use kubecortex_core::{
    ContextId, MetricQuery, MetricRange, MetricTarget, ObjectRef, PrometheusEndpoint, PvcFacts,
    QueryError, QueryErrorKind, QueryResult, WorkloadOwners, WorkloadResolution,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::UNIX_EPOCH;

/// The sample times of a range: `(start, end, step, count)`.
fn window(range: MetricRange) -> (u64, u64, u64, u64) {
    let step = range.step_seconds();
    let now = fixture_epoch()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let end = range.aligned_end(now);
    let start = end.saturating_sub(range.seconds());
    (start, end, step, range.seconds() / step + 1)
}

/// One series' samples over the window, as `[at, "value"]` pairs.
fn values(s: &FixtureSeries, query: MetricQuery, w: (u64, u64, u64, u64)) -> Vec<(u64, i64)> {
    let (start, end, step, count) = w;
    (0..count)
        .filter_map(|i| {
            let at = start + i * step;
            s.at(end - at, at).map(|v| (at, v))
        })
        .filter(|_| s.query == query)
        .collect()
}

fn json_values(query: MetricQuery, points: &[(u64, i64)]) -> Vec<Value> {
    points
        .iter()
        .map(|(at, v)| json!([at, prom_text(query.unit(), *v)]))
        .collect()
}

fn labels(pairs: &[(&str, &str)]) -> Value {
    let map: Map<String, Value> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Value::String((*v).to_owned())))
        .collect();
    Value::Object(map)
}

/// The labels a series answers with: a pod's per-container series carry `container`,
/// `namespace` and `pod`; a keyed series only its key; a whole-object series none.
fn series_labels(s: &FixtureSeries, pod: Option<(&str, &str)>) -> Value {
    match (s.key, pod) {
        ("", _) => labels(&[]),
        ("container", Some((namespace, name))) => labels(&[
            ("container", &s.container),
            ("namespace", namespace),
            ("pod", name),
        ]),
        (key, _) => labels(&[(key, &s.container)]),
    }
}

/// The series of one object (a pod, a node, a claim) for `query`.
fn object_result(
    all: Option<&Vec<FixtureSeries>>,
    query: MetricQuery,
    pod: Option<(&str, &str)>,
    w: (u64, u64, u64, u64),
) -> Vec<Value> {
    all.map_or_else(Vec::new, |all| {
        all.iter()
            .filter(|s| s.query == query)
            .map(|s| {
                json!({"metric": series_labels(s, pod), "values": json_values(query, &values(s, query, w))})
            })
            .collect()
    })
}

/// The pods `kube_pod_owner` attributes to `owners`, by name.
fn owned_pods<'a>(prom: &'a PromScenario, owners: &WorkloadOwners) -> Vec<&'a str> {
    let namespace = owners.workload.namespace.as_deref().unwrap_or_default();
    prom.pod_owner
        .iter()
        .filter(|((ns, _), (kind, owner))| {
            ns == namespace && *kind == owners.owner_kind && owners.owners.contains(owner)
        })
        .map(|((_, pod), _)| pod.as_str())
        .collect()
}

/// A pod's samples for `query`, summed over its containers at each time some container has one
/// (as `sum by (pod)` does).
fn pod_sum(
    prom: &PromScenario,
    namespace: &str,
    pod: &str,
    query: MetricQuery,
    w: (u64, u64, u64, u64),
) -> BTreeMap<u64, i64> {
    let mut sum: BTreeMap<u64, i64> = BTreeMap::new();
    if let Some(all) = prom.series.get(&(namespace.to_owned(), pod.to_owned())) {
        for s in all.iter().filter(|s| s.query == query) {
            for (at, v) in values(s, query, w) {
                let slot = sum.entry(at).or_insert(0);
                *slot = slot.saturating_add(v);
            }
        }
    }
    sum
}

fn workload_result(
    prom: &PromScenario,
    owners: &WorkloadOwners,
    query: MetricQuery,
    total: bool,
    w: (u64, u64, u64, u64),
) -> Vec<Value> {
    let namespace = owners.workload.namespace.as_deref().unwrap_or_default();
    if matches!(
        query,
        MetricQuery::TrafficRequests
            | MetricQuery::TrafficErrors
            | MetricQuery::LatencyP50
            | MetricQuery::LatencyP95
            | MetricQuery::CpuThrottled
    ) {
        // A ratio or a quantile is not a sum of its pods': the total has its own series.
        if total {
            return owners
                .owners
                .iter()
                .find_map(|o| prom.traffic_totals.get(&(namespace.to_owned(), o.clone())))
                .map_or_else(Vec::new, |all| {
                    object_result(Some(all), query, None, w)
                        .into_iter()
                        .filter(|s| s["values"].as_array().is_some_and(|v| !v.is_empty()))
                        .collect()
                });
        }
    } else if !matches!(
        query,
        MetricQuery::CpuUsage | MetricQuery::MemoryWorkingSet | MetricQuery::Restarts
    ) {
        return Vec::new();
    }
    let per_pod: Vec<(&str, BTreeMap<u64, i64>)> = owned_pods(prom, owners)
        .into_iter()
        .map(|pod| (pod, pod_sum(prom, namespace, pod, query, w)))
        .filter(|(_, sum)| !sum.is_empty())
        .collect();
    if total {
        let mut sum: BTreeMap<u64, i64> = BTreeMap::new();
        for (_, points) in &per_pod {
            for (at, v) in points {
                let slot = sum.entry(*at).or_insert(0);
                *slot = slot.saturating_add(*v);
            }
        }
        if sum.is_empty() {
            return Vec::new();
        }
        let points: Vec<(u64, i64)> = sum.into_iter().collect();
        return vec![json!({"metric": {}, "values": json_values(query, &points)})];
    }
    per_pod
        .into_iter()
        .map(|(pod, sum)| {
            let points: Vec<(u64, i64)> = sum.into_iter().collect();
            json!({"metric": {"pod": pod}, "values": json_values(query, &points)})
        })
        .collect()
}

fn key_of(object: &ObjectRef) -> (String, String) {
    (
        object.namespace.clone().unwrap_or_default(),
        object.name.clone(),
    )
}

/// One range answer.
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
    if endpoint.transport == kubecortex_core::MetricsTransport::External {
        return not_scripted();
    }
    if let Err(refusal) = crate::metrics::promql(query, metric_target, range) {
        return QueryResult::Unsupported {
            reason: refusal.to_string(),
        };
    }
    if let Some(refusal) = refused(prom, context, endpoint) {
        return refusal;
    }
    let w = window(range);
    let result: Vec<Value> = if prom.missing.contains(&query) {
        Vec::new()
    } else {
        match metric_target {
            MetricTarget::Pod(pod) => {
                let key = key_of(pod);
                object_result(prom.series.get(&key), query, Some((&key.0, &key.1)), w)
            }
            MetricTarget::Node(node) => object_result(prom.node_series.get(node), query, None, w),
            MetricTarget::Pvc(claim) => {
                object_result(prom.pvc_series.get(&key_of(claim)), query, None, w)
            }
            MetricTarget::WorkloadPods(owners) => workload_result(prom, owners, query, false, w),
            MetricTarget::WorkloadTotal(owners) => workload_result(prom, owners, query, true, w),
            // Refused above by the query table.
            MetricTarget::Workload(_) => Vec::new(),
        }
    };
    let (start, end, step, _) = w;
    let body = json!({"status": "success", "data": {"resultType": "matrix", "result": result}});
    match kubecortex_kube::prometheus::parse_range(&body) {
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

/// A workload's owners and pods as the API resolves them.
pub(super) fn workload_pods(
    scenario: &Scenario,
    workload: &ObjectRef,
) -> QueryResult<WorkloadResolution> {
    let found = scenario
        .prometheus
        .as_ref()
        .and_then(|p| p.workloads.get(&key_of(workload)).cloned());
    match found {
        Some(resolution) => snapshot(resolution),
        None => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(
                &workload.context,
                workload.namespace.as_deref(),
                workload.kind.as_str(),
            ),
            message: format!("{} {} not found", workload.kind.as_str(), workload.name),
        }),
    }
}

/// A claim's facts from the API.
pub(super) fn pvc_facts(scenario: &Scenario, claim: &ObjectRef) -> QueryResult<PvcFacts> {
    let found = scenario
        .prometheus
        .as_ref()
        .and_then(|p| p.claims.get(&key_of(claim)).cloned());
    match found {
        Some(facts) => snapshot(facts),
        None => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(
                &claim.context,
                claim.namespace.as_deref(),
                "PersistentVolumeClaim",
            ),
            message: format!("PersistentVolumeClaim {} not found", claim.name),
        }),
    }
}
