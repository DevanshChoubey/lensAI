//! Wave 16 phase 1 on `Api`: detection, confirmation, port-forward, Off, missing exporters and a
//! pod's history over the fixture. Expected values are `derived` by hand from the owner decisions
//! (docs/plans/wave-16.md, 2026-12-01) and from the fixture inputs written in
//! `fixture_backend/metrics_demo.rs`, never read back from the engine.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::fixture_backend::{PromAnswer, PromScenario, mock_kube_prom, mock_prom_candidates};
use crate::{ChartHeader, FixtureBackend, build_chart};
use kubecortex_core::{
    ContextId, Exporter, MetricQuery, MetricRange, MetricsSource, MetricsSourceStatus,
    MetricsTransport, ObjectRef, PortForwardAccess, QueryResult, ResourceKind, UnreachableCause,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn api_with(prom: &PromScenario, metrics_server: bool) -> Api {
    api_over(Arc::new(FixtureBackend::demo_with_prometheus(
        Some(prom),
        metrics_server,
    )))
}

fn settled(api: &Api) -> kubecortex_core::MetricsSourceView {
    wait_until(|| !api.metrics_source(&staging()).checking);
    api.metrics_source(&staging())
}

fn pod(namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        kind: ResourceKind::Pod,
        namespace: Some(namespace.to_owned()),
        name: name.to_owned(),
    }
}

#[test]
fn nothing_is_looked_for_until_a_metrics_screen_opens() {
    let api = api_with(&PromScenario::demo(), true);
    assert_eq!(
        api.metrics_source(&staging()).status,
        MetricsSourceStatus::NotChecked
    );
    // A pod's history is not asked before the source is known.
    assert!(
        api.pod_metrics_history(&pod("checkout", "x"), MetricRange::Hour1)
            .is_none()
    );
}

#[test]
fn one_candidate_is_offered_never_used_until_confirmed() {
    let api = api_with(&PromScenario::demo(), true);
    api.metrics_open(&staging());
    let view = settled(&api);
    assert_eq!(
        view.status,
        MetricsSourceStatus::Detected {
            candidates: vec![mock_kube_prom()]
        }
    );
    assert_eq!(view.endpoint, None);
    assert!(!view.can_query());
}

#[test]
fn several_candidates_are_listed_sorted_and_none_found_is_its_own_state() {
    let several = PromScenario {
        candidates: Ok(mock_prom_candidates()),
        ..PromScenario::demo()
    };
    let api_several = api_with(&several, true);
    api_several.metrics_open(&staging());
    let MetricsSourceStatus::Detected { candidates } = settled(&api_several).status else {
        panic!("several found");
    };
    // Sorted by namespace, then Service: monitoring/kube-prom..., monitoring/prometheus-...,
    // observability/vmsingle-metrics.
    let names: Vec<&str> = candidates.iter().map(|c| c.service.as_str()).collect();
    assert_eq!(
        names,
        [
            "kube-prom-prometheus",
            "prometheus-operated",
            "vmsingle-metrics"
        ]
    );

    let none = PromScenario {
        candidates: Ok(Vec::new()),
        ..PromScenario::demo()
    };
    let api_none = api_with(&none, true);
    api_none.metrics_open(&staging());
    assert_eq!(settled(&api_none).status, MetricsSourceStatus::NoneFound);
}

#[test]
fn a_forbidden_service_list_is_not_none_found() {
    let forbidden = PromScenario {
        candidates: Err("services is forbidden: cannot list resource \"services\"".to_owned()),
        ..PromScenario::demo()
    };
    let api = api_with(&forbidden, true);
    api.metrics_open(&staging());
    let view = settled(&api);
    assert_eq!(view.status, MetricsSourceStatus::NotChecked);
    assert!(view.discover_error.is_some_and(|e| e.contains("forbidden")));
}

#[test]
fn confirming_saves_the_service_through_the_proxy_and_checks_it() {
    let api = api_with(&PromScenario::demo(), true);
    api.metrics_open(&staging());
    settled(&api);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    let view = settled(&api);
    assert_eq!(
        view.status,
        MetricsSourceStatus::Reachable {
            flavour: kubecortex_core::PrometheusFlavour::Prometheus,
            version: Some("2.53.1".to_owned())
        }
    );
    let endpoint = view.endpoint.expect("an endpoint");
    assert_eq!(endpoint.transport, MetricsTransport::ServiceProxy);
    assert_eq!(view.forwarded, None);
    // The three exporters' series were all found.
    assert!(view.exporters.iter().all(|e| e.scraped));
    assert_eq!(
        api.settings_store().settings().metrics_source("staging-eu"),
        MetricsSource::use_candidate(&mock_kube_prom())
    );
}

#[test]
fn port_forward_is_offered_only_when_allowed_and_the_choice_is_kept() {
    let cannot = PromScenario {
        proxy: PromAnswer::CannotReach(
            "error trying to reach service: dial tcp 10.42.3.17:9090: i/o timeout".to_owned(),
        ),
        ..PromScenario::demo()
    };
    let api = api_with(&cannot, true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    let view = settled(&api);
    assert!(view.status.offers_port_forward(), "{:?}", view.status);
    assert!(api.metrics_use_port_forward(&staging()).expect("saved"));
    let view = settled(&api);
    assert!(matches!(view.status, MetricsSourceStatus::Reachable { .. }));
    assert_eq!(
        view.endpoint.map(|e| e.transport),
        Some(MetricsTransport::PortForward)
    );
    assert_eq!(
        view.forwarded.map(|f| f.pod),
        Some(crate::fixture_backend::MOCK_FORWARDED_POD.to_owned())
    );
    assert!(
        view.port_forward_why
            .is_some_and(|w| w.contains("i/o timeout"))
    );
    let MetricsSource::InCluster { transport, .. } =
        api.settings_store().settings().metrics_source("staging-eu")
    else {
        panic!("a Service is set");
    };
    assert_eq!(transport, MetricsTransport::PortForward);

    // Denied: the state says so and the click changes nothing.
    let denied = PromScenario {
        port_forward: PortForwardAccess::Denied,
        ..cannot
    };
    let api = api_with(&denied, true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    assert!(!settled(&api).status.offers_port_forward());
    assert!(!api.metrics_use_port_forward(&staging()).expect("no write"));
}

#[test]
fn no_answer_through_the_proxy_offers_port_forward_only_when_allowed_and_keeps_the_choice() {
    let silent = PromScenario {
        proxy: PromAnswer::NoAnswer,
        ..PromScenario::demo()
    };
    let api = api_with(&silent, true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    let view = settled(&api);
    assert_eq!(
        view.status,
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: kubecortex_kube::prometheus::QUERY_TIMEOUT.as_secs(),
            port_forward: PortForwardAccess::Allowed,
        }
    );
    assert!(api.metrics_use_port_forward(&staging()).expect("saved"));
    let view = settled(&api);
    assert!(matches!(view.status, MetricsSourceStatus::Reachable { .. }));
    assert_eq!(
        view.endpoint.map(|e| e.transport),
        Some(MetricsTransport::PortForward)
    );
    assert!(
        view.port_forward_why
            .is_some_and(|w| w.contains("no answer in 10 s"))
    );

    let denied = PromScenario {
        port_forward: PortForwardAccess::Denied,
        ..silent
    };
    let api = api_with(&denied, true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    assert!(!settled(&api).status.offers_port_forward());
    assert!(!api.metrics_use_port_forward(&staging()).expect("no write"));
}

#[test]
fn each_proxy_failure_is_its_own_state() {
    let cases = [
        (PromAnswer::AuthRefused(401), "auth"),
        (
            PromAnswer::NotPrometheus("HTTP 404: <html>".to_owned()),
            "wrong port",
        ),
        (
            PromAnswer::NoEndpoints("no endpoints available".to_owned()),
            "no endpoints",
        ),
        (
            PromAnswer::Forbidden("services/proxy forbidden".to_owned()),
            "forbidden",
        ),
    ];
    for (answer, name) in cases {
        let api = api_with(
            &PromScenario {
                proxy: answer,
                ..PromScenario::demo()
            },
            true,
        );
        api.metrics_use_candidate(&staging(), &mock_kube_prom())
            .expect("saved");
        let status = settled(&api).status;
        let ok = match name {
            "auth" => status == MetricsSourceStatus::BackendAuthRefused { status: 401 },
            "wrong port" => matches!(
                status,
                MetricsSourceStatus::Unreachable {
                    cause: UnreachableCause::NotPrometheus,
                    ..
                }
            ),
            "no endpoints" => matches!(
                status,
                MetricsSourceStatus::Unreachable {
                    cause: UnreachableCause::NoEndpoints,
                    ..
                }
            ),
            _ => matches!(
                status,
                MetricsSourceStatus::ProxyForbidden {
                    port_forward: PortForwardAccess::Allowed,
                    ..
                }
            ),
        };
        assert!(ok, "{name}: {status:?}");
    }
}

#[test]
fn off_looks_for_nothing() {
    let api = api_with(&PromScenario::demo(), true);
    api.set_metrics_source(&staging(), MetricsSource::Off)
        .expect("saved");
    api.metrics_open(&staging());
    let view = api.metrics_source(&staging());
    assert_eq!(view.status, MetricsSourceStatus::Off);
    assert!(!view.checking);
    assert_eq!(view.candidates, Vec::new());
}

#[test]
fn missing_exporters_make_only_their_chart_unsupported() {
    let missing = PromScenario {
        missing: vec![MetricQuery::Restarts],
        ..PromScenario::demo()
    };
    let api = api_with(&missing, true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    let view = settled(&api);
    assert_eq!(
        view.status,
        MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::KubeStateMetrics]
        }
    );
    let history = wait_ticket(
        api.pod_metrics_history(
            &pod("payments", "payments-gateway-66b4d7c8f-lm5sd"),
            MetricRange::Hour1,
        )
        .expect("the source can be asked"),
    );
    let kinds: Vec<(MetricQuery, bool)> = history
        .charts
        .iter()
        .map(|(q, r)| (*q, matches!(r, QueryResult::Unsupported { .. })))
        .collect();
    assert_eq!(
        kinds,
        [
            (MetricQuery::CpuUsage, false),
            (MetricQuery::MemoryWorkingSet, false),
            (MetricQuery::Restarts, true),
            // Wave 17 added the network and filesystem I/O charts (cAdvisor): still drawn
            // when kube-state-metrics is missing (p07).
            (MetricQuery::NetRx, false),
            (MetricQuery::NetTx, false),
            (MetricQuery::PodFsRead, false),
            (MetricQuery::PodFsWrite, false),
        ]
    );
}

#[test]
fn a_pods_history_has_the_ladder_step_and_the_restart_count() {
    let api = api_with(&PromScenario::demo(), true);
    api.metrics_use_candidate(&staging(), &mock_kube_prom())
        .expect("saved");
    settled(&api);
    let history = wait_ticket(
        api.pod_metrics_history(
            &pod("payments", "payments-gateway-66b4d7c8f-lm5sd"),
            MetricRange::Hour1,
        )
        .expect("the source can be asked"),
    );
    let (_, QueryResult::Value(restarts)) = &history.charts[2] else {
        panic!("restarts answered");
    };
    // 1 h: max(15, ceil(3600 / 250) = 15) = 15 s, the ladder's first step; 3600 / 15 + 1 = 241
    // sample times.
    assert_eq!(restarts.value.step_seconds, 15);
    let chart = build_chart(MetricQuery::Restarts, &restarts.value, None);
    assert_eq!(chart.points, 241);
    assert!(chart.steps);
    // The fixture's gateway restarted 17 times (bumps 2 min + k * 170 s ago, k = 0..17, all
    // inside the pod's 52 minutes), so the latest sample is 17.
    let ChartHeader::PodTotal { value, .. } = chart.header else {
        panic!("one series, a total");
    };
    assert_eq!(value, 17);
}

#[test]
fn now_comes_from_metrics_server_and_its_absence_is_unsupported() {
    let api_ok = api_with(&PromScenario::demo(), true);
    let QueryResult::Value(now) =
        wait_ticket(api_ok.pod_usage_now(&pod("checkout", "checkout-api-7d9f8c6b5-2xkqp")))
    else {
        panic!("metrics-server answers");
    };
    // The fixture's input: 205 millicores and 322 MiB = 322 * 1048576 bytes.
    assert_eq!(now.value.cpu_millis, 205);
    assert_eq!(now.value.memory_bytes, 337_641_472);

    let api_none = api_with(&PromScenario::demo(), false);
    assert_eq!(
        wait_ticket(api_none.pod_usage_now(&pod("checkout", "checkout-api-7d9f8c6b5-2xkqp"))),
        QueryResult::Unsupported {
            reason: "no metrics server".to_owned()
        }
    );
}
