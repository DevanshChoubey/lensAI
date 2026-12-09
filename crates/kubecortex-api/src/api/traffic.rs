//! The Traffic section's read (Wave 38): five closed queries per workload, each asked for the
//! workload as a whole and for its pods, through the same asker, cache and source as the history
//! charts. Nothing here is free-form `PromQL`; the strings are in `metrics::queries`.

use super::metrics_objects::{Asker, note_read};
use super::{Api, Ticket};
use crate::metrics::{ProbeVerdict, RangeReply};
use kubecortex_core::{
    Freshness, MetricQuery, MetricRange, MetricTarget, ObjectRef, QueryResult, ResultScope,
    Snapshot, TileState, TrafficPod, TrafficReport, TrafficTile, odd_pod_out,
};
use std::collections::BTreeMap;

/// The Traffic tiles, in the order drawn.
pub const TRAFFIC_TILES: [MetricQuery; 5] = [
    MetricQuery::TrafficRequests,
    MetricQuery::TrafficErrors,
    MetricQuery::LatencyP50,
    MetricQuery::LatencyP95,
    MetricQuery::CpuThrottled,
];

/// The newest sample of the one series a total answers.
fn tile_state(result: &QueryResult<RangeReply>) -> TileState {
    match result {
        QueryResult::Value(found) => match found.value.answer.series.as_slice() {
            [] => TileState::NoSamples,
            [one] => one
                .points
                .last()
                .map_or(TileState::NoSamples, |p| TileState::Value(p.value)),
            many => TileState::Failed(format!(
                "the source answered {} series for one figure",
                many.len()
            )),
        },
        QueryResult::Unsupported { reason } => TileState::Unsupported(reason.clone()),
        QueryResult::Error(e) => TileState::Failed(e.message.clone()),
    }
}

/// Each pod's newest sample.
fn by_pod(result: &QueryResult<RangeReply>) -> BTreeMap<String, i64> {
    let QueryResult::Value(found) = result else {
        return BTreeMap::new();
    };
    found
        .value
        .answer
        .series
        .iter()
        .filter_map(|s| {
            let pod = s.labels.get("pod")?;
            let last = s.points.last()?;
            Some((pod.clone(), last.value))
        })
        .collect()
}

fn dropped(result: &QueryResult<RangeReply>) -> usize {
    match result {
        QueryResult::Value(found) => found.value.dropped.len(),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => 0,
    }
}

impl Api {
    /// A workload's Traffic section: requests per second, the 5xx share, p50 and p95 latency from
    /// the pods' Istio proxies, and CPU throttling from cAdvisor, over the last five minutes, for
    /// the workload and per pod, with the odd pod out. `None` when no Prometheus can be asked for
    /// the workload's context (the section says Not set, or why it cannot be read).
    pub fn workload_traffic(
        &self,
        workload: &ObjectRef,
    ) -> Option<Ticket<QueryResult<TrafficReport>>> {
        let asker = self.asker(&workload.context)?;
        let workload = workload.clone();
        let span = tracing::info_span!("workload_traffic", workload = %workload.name);
        Some(self.spawn_ticket(span, async move { traffic(asker, workload).await }))
    }
}

/// The Traffic series are not in the tabs' probe (a cluster without a mesh is not "missing an
/// exporter"), so they get their own: what is missing becomes that tile's `Unsupported`.
async fn with_traffic_probe(asker: Asker) -> Asker {
    let probe: Option<ProbeVerdict> = match asker
        .backend
        .prometheus_probe(
            &asker.context,
            asker.endpoint.clone(),
            TRAFFIC_TILES.to_vec(),
        )
        .await
    {
        QueryResult::Value(found) => Some(found.value),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    };
    Asker {
        verdict: probe,
        ..asker
    }
}

/// Puts `value` in the column of `query`; the table has requests, errors, p95 and throttling.
fn set_figure(row: &mut TrafficPod, query: MetricQuery, value: i64) {
    let slot = match query {
        MetricQuery::TrafficRequests => &mut row.requests,
        MetricQuery::TrafficErrors => &mut row.errors,
        MetricQuery::LatencyP95 => &mut row.p95,
        MetricQuery::CpuThrottled => &mut row.throttled,
        MetricQuery::LatencyP50
        | MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::PodOwners
        | MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => return,
    };
    *slot = Some(value);
}

/// The resolved pods with no row, sorted.
fn silent_pods(resolved: &[kubecortex_core::WorkloadPod], rows: &[TrafficPod]) -> Vec<String> {
    let mut silent: Vec<String> = resolved
        .iter()
        .map(|p| p.name.clone())
        .filter(|name| !rows.iter().any(|p| &p.pod == name))
        .collect();
    silent.sort();
    silent
}

async fn traffic(asker: Asker, workload: ObjectRef) -> QueryResult<TrafficReport> {
    if let Some(reason) = asker
        .verdict
        .as_ref()
        .and_then(|v| v.refusal(MetricQuery::PodOwners))
    {
        return QueryResult::Unsupported {
            reason: format!(
                "{reason} Without it Prometheus cannot tell which pods belong to {}.",
                workload.name
            ),
        };
    }
    let resolution = match asker.backend.workload_pods(&workload).await {
        QueryResult::Value(found) => found.value,
        QueryResult::Unsupported { reason } => return QueryResult::Unsupported { reason },
        QueryResult::Error(e) => return QueryResult::Error(e),
    };
    let asker = with_traffic_probe(asker).await;
    let range = MetricRange::Minutes15;
    let (mut read_at, mut cached) = (None, true);
    let mut tiles = Vec::new();
    let mut rows: BTreeMap<String, TrafficPod> = BTreeMap::new();
    let mut left_out = 0;
    for query in TRAFFIC_TILES {
        let total = asker
            .ask(
                query,
                MetricTarget::WorkloadTotal(resolution.owners.clone()),
                range,
            )
            .await;
        note_read(&mut read_at, &mut cached, &total);
        tiles.push(TrafficTile {
            query,
            state: tile_state(&total.result),
        });
        // p50 is a tile only; the table has requests, errors, p95 and throttling.
        if query == MetricQuery::LatencyP50 {
            continue;
        }
        let pods = asker
            .ask(
                query,
                MetricTarget::WorkloadPods(resolution.owners.clone()),
                range,
            )
            .await;
        note_read(&mut read_at, &mut cached, &pods);
        left_out = left_out.max(dropped(&pods.result));
        for (pod, value) in by_pod(&pods.result) {
            let row = rows.entry(pod.clone()).or_insert_with(|| TrafficPod {
                pod,
                ..TrafficPod::default()
            });
            set_figure(row, query, value);
        }
    }
    let pods: Vec<TrafficPod> = rows.into_values().collect();
    let silent = silent_pods(&resolution.pods, &pods);
    let odd = odd_pod_out(&pods);
    let at = read_at.unwrap_or_else(|| asker.clock.now());
    QueryResult::Value(Snapshot {
        value: TrafficReport {
            endpoint: asker.endpoint.clone(),
            read_at,
            tiles,
            pods,
            silent,
            left_out,
            odd,
        },
        freshness: Freshness::Snapshot { at },
        scope: ResultScope::Complete,
    })
}
