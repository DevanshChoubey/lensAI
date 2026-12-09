//! Turning a range answer into series and gaps, and proxy failures into source states (Wave 16
//! phase 0).
//!
//! Provenance: sample and timestamp formats are `derived` from the Prometheus HTTP API page,
//! <https://prometheus.io/docs/prometheus/latest/querying/api/>, read 2026-12-01 (values are
//! decimal strings, timestamps Unix seconds that may be fractional, the example
//! `1435781451.781`). The highest-peak rule and the port-forward offers are owner decisions of
//! 2026-12-01 (`docs/plans/wave-16.md`). Every expected value is worked by hand in the test.

use super::convert::{
    FailureVerdict, MetricAnswer, classify_failure, convert_range, present_names,
};
use kubecortex_core::{
    MetricGap, MetricPoint, MetricQuery, MetricUnit, MetricsSourceStatus, PortForwardAccess,
    ResultScope,
};
use kubecortex_kube::prometheus::{ProxyFailure, parse_instant, parse_range};
use serde_json::json;

fn range(result: &serde_json::Value) -> kubecortex_kube::prometheus::RangeAnswer {
    parse_range(
        &json!({ "status": "success", "data": { "resultType": "matrix", "result": result } }),
    )
    .unwrap()
}

#[test]
fn cores_become_millicores_rounded_up_and_seconds_become_millis() {
    // "0.25" cores = 250 m; "0.0001" cores = 0.1 m, rounded up to 1 m (never shown as 0).
    // 1435781451.781 s = 1_435_781_451_781 ms; 1435781466 s = 1_435_781_466_000 ms.
    let answer = range(&json!([
        { "metric": { "container": "app" }, "values": [
            [1_435_781_451.781, "0.25"], [1_435_781_466, "0.0001"]
        ]}
    ]));
    let MetricAnswer { series, gaps } = convert_range(MetricQuery::CpuUsage, &answer);
    assert_eq!(gaps, Vec::<MetricGap>::new());
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].unit, MetricUnit::Millicores);
    assert_eq!(
        series[0].points,
        vec![
            MetricPoint {
                at_millis: 1_435_781_451_781,
                value: 250
            },
            MetricPoint {
                at_millis: 1_435_781_466_000,
                value: 1
            },
        ]
    );
}

#[test]
fn bytes_in_exponent_form_are_exact() {
    // "1.5e+09" bytes = 1_500_000_000.
    let answer = range(&json!([{ "metric": {}, "values": [[1, "1.5e+09"]] }]));
    let converted = convert_range(MetricQuery::MemoryWorkingSet, &answer);
    assert_eq!(converted.series[0].points[0].value, 1_500_000_000);
}

#[test]
fn skipped_samples_become_gaps_per_series() {
    // Series {pod="a"}: one NaN and one +Inf ("Inf") of three points -> 2 non-finite.
    // Series {pod="b"}: one unreadable value -> 1 unreadable.
    let answer = range(&json!([
        { "metric": { "pod": "a" }, "values": [[1, "NaN"], [2, "Inf"], [3, "4"]] },
        { "metric": { "pod": "b" }, "values": [[1, "x"], [2, "5"]] }
    ]));
    let converted = convert_range(MetricQuery::Restarts, &answer);
    assert_eq!(
        converted.gaps,
        vec![
            MetricGap::NonFiniteSamples {
                series: r#"{pod="a"}"#.into(),
                count: 2
            },
            MetricGap::UnreadableSamples {
                series: r#"{pod="b"}"#.into(),
                count: 1
            },
        ]
    );
    assert_eq!(
        converted.scope(),
        ResultScope::Partial {
            missing: vec![
                r#"1 samples of {pod="b"} could not be read"#.into(),
                r#"2 samples of {pod="a"} were not finite (NaN or infinite)"#.into(),
            ]
        }
    );
}

#[test]
fn a_value_too_large_for_the_unit_is_unreadable_not_clamped() {
    // 1e19 bytes is above i64::MAX (about 9.22e18): left out and named, never clamped.
    let answer = range(&json!([{ "metric": { "pod": "a" }, "values": [[1, "1e19"], [2, "3"]] }]));
    let converted = convert_range(MetricQuery::MemoryWorkingSet, &answer);
    assert_eq!(converted.series[0].points.len(), 1);
    assert_eq!(converted.series[0].points[0].value, 3);
    assert_eq!(
        converted.gaps,
        vec![MetricGap::UnreadableSamples {
            series: r#"{pod="a"}"#.into(),
            count: 1
        }]
    );
}

#[test]
fn the_eight_highest_peaks_are_drawn_and_the_rest_named() {
    // Ten series p00..p09; series pNN peaks at NN except p03 and p07, which peak at 100 and 50.
    // Peaks, highest first: p03 (100), p07 (50), p09 (9), p08 (8), p06, p05, p04, p02 -> drawn.
    // Lowest two: p01 (1) and p00 (0) -> named as not shown. Drawn ones come back sorted by labels.
    let mut result = Vec::new();
    for i in 0..10u32 {
        let peak = match i {
            3 => 100,
            7 => 50,
            other => other,
        };
        result.push(json!({ "metric": { "pod": format!("p{i:02}") },
            "values": [[1, "0"], [2, peak.to_string()], [3, "0"]] }));
    }
    let converted = convert_range(MetricQuery::Restarts, &range(&json!(result)));
    let drawn: Vec<&str> = converted
        .series
        .iter()
        .map(|s| s.labels["pod"].as_str())
        .collect();
    assert_eq!(
        drawn,
        vec!["p02", "p03", "p04", "p05", "p06", "p07", "p08", "p09"]
    );
    assert_eq!(
        converted.gaps,
        vec![MetricGap::SeriesDropped {
            series: vec![r#"{pod="p00"}"#.into(), r#"{pod="p01"}"#.into()]
        }]
    );
}

#[test]
fn equal_peaks_are_ranked_by_labels_and_empty_series_last() {
    // Nine series with peak 5 (q0..q8) and one with no points (a). The empty one ranks last and is
    // dropped even though its labels sort first; of the nine equal peaks q8 sorts last and goes.
    let mut result = vec![json!({ "metric": { "pod": "a" }, "values": [] })];
    for i in 0..9 {
        result.push(json!({ "metric": { "pod": format!("q{i}") }, "values": [[1, "5"]] }));
    }
    let converted = convert_range(MetricQuery::Restarts, &range(&json!(result)));
    assert_eq!(converted.series.len(), 8);
    assert_eq!(
        converted.gaps,
        vec![MetricGap::SeriesDropped {
            series: vec![r#"{pod="a"}"#.into(), r#"{pod="q8"}"#.into()]
        }]
    );
}

#[test]
fn on_equal_peaks_the_series_still_reporting_is_kept_before_the_name_decides() {
    // Owner decision 2026-12-01 (w05): restarts often tie at 0, and a tie must not hide the pods
    // still running behind pods that ended. Eight old pods "a0".."a7" (they sort first) last
    // reported at t = 100 s; two current pods "z0" and "z1" last reported at t = 200 s. All ten
    // peak at 0. Ranking: peak (all 0), then latest last sample first, so z0 and z1 come first;
    // then labels among the old pods: a0..a5 fill the other six places, a6 and a7 are dropped.
    let mut result = Vec::new();
    for i in 0..8 {
        result.push(json!({ "metric": { "pod": format!("a{i}") },
            "values": [[50, "0"], [100, "0"]] }));
    }
    for i in 0..2 {
        result.push(json!({ "metric": { "pod": format!("z{i}") },
            "values": [[150, "0"], [200, "0"]] }));
    }
    let converted = convert_range(MetricQuery::Restarts, &range(&json!(result)));
    let drawn: Vec<&str> = converted
        .series
        .iter()
        .map(|s| s.labels["pod"].as_str())
        .collect();
    assert_eq!(drawn, vec!["a0", "a1", "a2", "a3", "a4", "a5", "z0", "z1"]);
    assert_eq!(
        converted.gaps,
        vec![MetricGap::SeriesDropped {
            series: vec![r#"{pod="a6"}"#.into(), r#"{pod="a7"}"#.into()]
        }]
    );
}

#[test]
fn negative_peaks_rank_below_zero() {
    // A gauge can be negative: -1 is a lower peak than 0.
    let mut result = vec![json!({ "metric": { "pod": "neg" }, "values": [[1, "-1"]] })];
    for i in 0..8 {
        result.push(json!({ "metric": { "pod": format!("z{i}") }, "values": [[1, "0"]] }));
    }
    let converted = convert_range(MetricQuery::Restarts, &range(&json!(result)));
    assert_eq!(
        converted.gaps,
        vec![MetricGap::SeriesDropped {
            series: vec![r#"{pod="neg"}"#.into()]
        }]
    );
}

#[test]
fn warnings_are_gaps() {
    let answer = parse_range(
        &json!({ "status": "success", "warnings": ["store gateway timed out"],
        "data": { "resultType": "matrix", "result": [] } }),
    )
    .unwrap();
    let converted = convert_range(MetricQuery::CpuUsage, &answer);
    assert_eq!(
        converted.gaps,
        vec![MetricGap::Warning("store gateway timed out".into())]
    );
    assert_eq!(converted.series, Vec::new());
}

#[test]
fn a_complete_answer_has_a_complete_scope() {
    let converted = convert_range(MetricQuery::CpuUsage, &range(&json!([])));
    assert_eq!(converted.scope(), ResultScope::Complete);
}

#[test]
fn present_names_come_from_the_probe_answer() {
    let answer = parse_instant(
        &json!({ "status": "success", "data": { "resultType": "vector", "result": [
            { "metric": { "__name__": "kube_pod_info" }, "value": [1, "12"] },
            { "metric": { "__name__": "node_cpu_seconds_total" }, "value": [1, "96"] },
            { "metric": {}, "value": [1, "3"] }
        ]}}),
    )
    .unwrap();
    let names: Vec<String> = present_names(&answer).into_iter().collect();
    assert_eq!(names, vec!["kube_pod_info", "node_cpu_seconds_total"]);
}

#[test]
fn proxy_failures_map_to_their_own_states() {
    let pf = PortForwardAccess::NotChecked;
    let cases = [
        (
            ProxyFailure::Forbidden {
                message: "m".into(),
            },
            FailureVerdict::Source(MetricsSourceStatus::ProxyForbidden {
                detail: "m".into(),
                port_forward: pf,
            }),
        ),
        (
            ProxyFailure::ApiServerUnauthorized {
                message: "m".into(),
            },
            FailureVerdict::ContextAuthExpired {
                message: "m".into(),
            },
        ),
        (
            ProxyFailure::BackendAuthRefused { status: 401 },
            FailureVerdict::Source(MetricsSourceStatus::BackendAuthRefused { status: 401 }),
        ),
        (
            ProxyFailure::ControlPlaneCannotReach { detail: "d".into() },
            FailureVerdict::Source(MetricsSourceStatus::ControlPlaneCannotReach {
                detail: "d".into(),
                port_forward: pf,
            }),
        ),
        (
            ProxyFailure::NoEndpoints { detail: "d".into() },
            FailureVerdict::Source(MetricsSourceStatus::Unreachable {
                cause: kubecortex_core::UnreachableCause::NoEndpoints,
                detail: "no ready endpoints: d".into(),
            }),
        ),
        (
            ProxyFailure::ServiceNotFound {
                message: "m".into(),
            },
            FailureVerdict::Source(MetricsSourceStatus::Unreachable {
                cause: kubecortex_core::UnreachableCause::ServiceNotFound,
                detail: "Service not found: m".into(),
            }),
        ),
        (
            ProxyFailure::Unexpected {
                status: 502,
                detail: "d".into(),
            },
            FailureVerdict::Source(MetricsSourceStatus::Unreachable {
                cause: kubecortex_core::UnreachableCause::Other,
                detail: "HTTP 502: d".into(),
            }),
        ),
    ];
    for (failure, expected) in cases {
        assert_eq!(classify_failure(&failure, pf), expected, "{failure:?}");
    }
}

#[test]
fn a_forbidden_proxy_offers_port_forward_only_when_the_review_allowed_it() {
    let failure = ProxyFailure::Forbidden {
        message: "m".into(),
    };
    let offered = |access| match classify_failure(&failure, access) {
        FailureVerdict::Source(status) => status.offers_port_forward(),
        FailureVerdict::ContextAuthExpired { .. } => false,
    };
    assert!(offered(PortForwardAccess::Allowed));
    assert!(!offered(PortForwardAccess::Denied));
    assert!(!offered(PortForwardAccess::NotChecked));
}

#[cfg(feature = "fixtures")]
#[tokio::test]
async fn the_fixture_backend_answers_node_queries_now_they_are_wired() {
    // Wave 17 changed this test: phase 1 pinned node queries as Unsupported "until wired";
    // phase 2 wires them. A node the scenario has no series for answers with no series (never
    // a zero line), and the probe answers for node-exporter's CPU metric.
    use crate::{ClusterBackend, FixtureBackend};
    use kubecortex_core::{
        ContextId, MetricRange, MetricTarget, MetricsTransport, PrometheusEndpoint,
        PrometheusFlavour, QueryResult,
    };
    let backend = FixtureBackend::demo();
    let context = ContextId("staging-eu".into());
    let endpoint = PrometheusEndpoint {
        namespace: "monitoring".into(),
        service: "prometheus-k8s".into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
        external: None,
    };
    let range = backend
        .prometheus_query_range(
            &context,
            endpoint.clone(),
            MetricQuery::CpuUsed,
            MetricTarget::Node("node-a1".into()),
            MetricRange::Hour1,
        )
        .await;
    let QueryResult::Value(reply) = range else {
        panic!("{range:?}");
    };
    assert!(reply.value.answer.series.is_empty(), "{reply:?}");
    assert_eq!(reply.value.step_seconds, 15);
    let probe = backend
        .prometheus_probe(&context, endpoint, vec![MetricQuery::CpuUsed])
        .await;
    let QueryResult::Value(verdict) = probe else {
        panic!("{probe:?}");
    };
    assert!(verdict.value.missing.is_empty(), "{verdict:?}");
}

#[test]
fn control_plane_cannot_reach_offers_port_forward_only_when_the_review_allowed_it() {
    let failure = ProxyFailure::ControlPlaneCannotReach {
        detail: "dial tcp: i/o timeout".into(),
    };
    let offered = |access| match classify_failure(&failure, access) {
        FailureVerdict::Source(status) => status.offers_port_forward(),
        FailureVerdict::ContextAuthExpired { .. } => false,
    };
    assert!(offered(PortForwardAccess::Allowed));
    assert!(!offered(PortForwardAccess::Denied));
    assert!(!offered(PortForwardAccess::NotChecked));
}
