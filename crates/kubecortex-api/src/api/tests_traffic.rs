//! Wave 38 on `Api`: the Traffic section's tiles, per-pod table and odd pod out, over the fixture.
//! provenance: derived. The scripted levels are in `fixture_backend/metrics_demo_traffic.rs` (the
//! mock's `gred` figures: 182/s, 0.4%, p50 38 ms, p95 640 ms, 11% throttled; pods 61/60/61 per
//! second, p95 120/118/1900 ms, 2/3/31% throttled); the fixture has no wobble for these series
//! (swing 0), so the expected integers are the scripted ones, converted by hand: 182/s is `182_000`
//! thousandths, 0.4% is `4_000` parts per million, 11% is `110_000`.

use super::Api;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::FixtureBackend;
use crate::fixture_backend::{PromScenario, mock_kube_prom};
use kubecortex_core::{
    ContextId, MetricQuery, ObjectRef, OddFigure, QueryResult, ResourceKind, TileState,
    TrafficReport,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn ready(prom: &PromScenario) -> Api {
    let api = api_over(Arc::new(FixtureBackend::demo_with_prometheus(
        Some(prom),
        true,
    )));
    api.metrics_open(&staging());
    wait_until(|| !api.metrics_source(&staging()).checking);
    let saved = api.metrics_use_candidate(&staging(), &mock_kube_prom());
    assert!(saved.is_ok(), "{saved:?}");
    wait_until(|| !api.metrics_source(&staging()).checking);
    api
}

fn checkout_api() -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: Some("checkout".to_owned()),
        kind: ResourceKind::Deployment,
        name: "checkout-api".to_owned(),
    }
}

#[cfg(test)]
fn read(prom: &PromScenario) -> TrafficReport {
    let api = ready(prom);
    let answer = wait_ticket(api.workload_traffic(&checkout_api()).expect("asked"));
    match answer {
        QueryResult::Value(found) => found.value,
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => panic!("expected a report"),
    }
}

#[cfg(test)]
fn tile(report: &TrafficReport, query: MetricQuery) -> &TileState {
    &report
        .tiles
        .iter()
        .find(|t| t.query == query)
        .expect("the tile")
        .state
}

#[test]
fn the_tiles_are_the_workloads_own_figures_and_the_slow_throttled_pod_is_marked() {
    let report = read(&PromScenario::demo().with_traffic());
    assert_eq!(
        report
            .tiles
            .iter()
            .map(|t| (t.query, t.state.clone()))
            .collect::<Vec<_>>(),
        [
            (MetricQuery::TrafficRequests, TileState::Value(182_000)),
            (MetricQuery::TrafficErrors, TileState::Value(4_000)),
            (MetricQuery::LatencyP50, TileState::Value(38)),
            (MetricQuery::LatencyP95, TileState::Value(640)),
            (MetricQuery::CpuThrottled, TileState::Value(110_000)),
        ]
    );
    // Three pods, in name order: 2xkqp, 9wq4m, k7c2n.
    let rows: Vec<_> = report
        .pods
        .iter()
        .map(|p| {
            (
                p.pod.rsplit('-').next().unwrap_or_default(),
                p.requests,
                p.errors,
                p.p95,
                p.throttled,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("2xkqp", Some(61_000), Some(3_000), Some(120), Some(20_000)),
            ("9wq4m", Some(60_000), Some(2_000), Some(118), Some(30_000)),
            (
                "k7c2n",
                Some(61_000),
                Some(8_000),
                Some(1_900),
                Some(310_000)
            ),
        ]
    );
    // Others' p95 for k7c2n are [120, 118]: the lower middle is 118; 1900 >= 4 * 118 and 1900 - 118
    // >= 100. Others' throttling [20_000, 30_000]: lower middle 20_000; 310_000 - 20_000 >= 200_000.
    // Errors: 8_000 - 2_000 = 6_000 < 50_000, so not on errors.
    let odd = report.odd.expect("one pod stands out");
    assert!(odd.pod.ends_with("k7c2n"));
    assert_eq!(odd.figures, [OddFigure::P95, OddFigure::Throttled]);
    assert_eq!(odd.others, [118, 20_000]);
    assert_eq!(report.silent, Vec::<String>::new());
}

#[test]
fn without_a_mesh_the_request_tiles_are_unsupported_and_throttling_is_still_read() {
    let report = read(&PromScenario::demo().with_traffic().without_mesh());
    for query in [
        MetricQuery::TrafficRequests,
        MetricQuery::TrafficErrors,
        MetricQuery::LatencyP50,
        MetricQuery::LatencyP95,
    ] {
        match tile(&report, query) {
            TileState::Unsupported(reason) => {
                assert!(reason.contains("istio_"), "{query:?}: {reason}");
            }
            TileState::Value(_) | TileState::NoSamples | TileState::Failed(_) => {
                panic!("{query:?}: expected Unsupported")
            }
        }
    }
    assert_eq!(
        tile(&report, MetricQuery::CpuThrottled),
        &TileState::Value(110_000)
    );
    // Only throttling has per-pod samples, and 20_000, 30_000, 310_000 make k7c2n the odd one.
    assert!(
        report
            .pods
            .iter()
            .all(|p| p.requests.is_none() && p.p95.is_none())
    );
    let odd = report.odd.expect("throttling alone marks it");
    assert_eq!(odd.figures, [OddFigure::Throttled]);
}

#[test]
fn a_pod_with_no_series_is_named_and_is_not_a_row_of_zeros() {
    let report = read(
        &PromScenario::demo()
            .with_traffic()
            .without_pod_traffic("checkout", "checkout-api-7d9f8c6b5-k7c2n"),
    );
    assert_eq!(report.pods.len(), 2);
    assert_eq!(report.silent, ["checkout-api-7d9f8c6b5-k7c2n"]);
    // Two pods are too few to say one stands out.
    assert_eq!(report.odd, None);
}

#[test]
fn a_workload_with_no_traffic_series_has_no_samples_not_zero() {
    // The default demo has no Traffic series at all, and the mesh is probed as present.
    let api = ready(&PromScenario::demo());
    let answer = wait_ticket(api.workload_traffic(&checkout_api()).expect("asked"));
    let QueryResult::Value(found) = answer else {
        panic!("expected a report");
    };
    assert_eq!(
        tile(&found.value, MetricQuery::TrafficRequests),
        &TileState::NoSamples
    );
    assert_eq!(found.value.pods, Vec::new());
}

#[test]
fn no_source_means_no_ticket() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    assert!(api.workload_traffic(&checkout_api()).is_none());
}
