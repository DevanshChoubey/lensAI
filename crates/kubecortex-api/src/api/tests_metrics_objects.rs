//! Wave 17 on `Api`: node, workload and claim history and "now", pod I/O, the history cache and
//! the exporter rows, over the fixture. Expected values are derived by hand from the fixture's
//! scripted levels (no wobble), never copied from an engine run.

use super::Api;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::fixture_backend::{PromScenario, mock_kube_prom};
use crate::{FixtureBackend, NO_POD_FS, NO_VOLUME_STATS, ObjectBody, no_pod_owner_reason};
use kubecortex_core::{
    ClaimPhase, ContextId, Exporter, MetricQuery, MetricRange, NodeNow, ObjectRef, PodPhase,
    QueryResult, ResourceKind, WorkloadNow,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

/// An `Api` whose source is confirmed and checked.
fn ready(prom: &PromScenario, metrics_server: bool) -> Api {
    let api = api_over(Arc::new(FixtureBackend::demo_with_prometheus(
        Some(prom),
        metrics_server,
    )));
    api.metrics_open(&staging());
    wait_until(|| !api.metrics_source(&staging()).checking);
    let saved = api.metrics_use_candidate(&staging(), &mock_kube_prom());
    assert!(saved.is_ok(), "{saved:?}");
    wait_until(|| !api.metrics_source(&staging()).checking);
    api
}

fn object(kind: ResourceKind, namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: Some(namespace.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

const NODE: &str = "ip-10-4-2-57.example.internal";
const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";

fn unsupported_reason(answer: &QueryResult<crate::RangeReply>) -> Option<&str> {
    match answer {
        QueryResult::Unsupported { reason } => Some(reason),
        QueryResult::Value(_) | QueryResult::Error(_) => None,
    }
}

#[test]
fn a_pod_with_no_filesystem_series_is_unsupported_not_zero_io() {
    let api = ready(
        &PromScenario::demo().without_pod_fs("payments", GATEWAY),
        true,
    );
    let history = wait_ticket(
        api.pod_metrics_history(
            &object(ResourceKind::Pod, "payments", GATEWAY),
            MetricRange::Hour1,
        )
        .expect("asked"),
    );
    let reasons: Vec<(MetricQuery, Option<&str>)> = history
        .charts
        .iter()
        .map(|(q, a)| (*q, unsupported_reason(a)))
        .collect();
    assert_eq!(
        reasons,
        [
            (MetricQuery::CpuUsage, None),
            (MetricQuery::MemoryWorkingSet, None),
            (MetricQuery::Restarts, None),
            (MetricQuery::NetRx, None),
            (MetricQuery::NetTx, None),
            (MetricQuery::PodFsRead, Some(NO_POD_FS)),
            (MetricQuery::PodFsWrite, Some(NO_POD_FS)),
        ]
    );
}

#[test]
fn a_second_read_within_one_step_is_cached_and_read_again_asks_the_source() {
    // The test clock does not move, so the second ask is younger than the 15 s step.
    let api = ready(&PromScenario::demo(), true);
    let pod = object(ResourceKind::Pod, "payments", GATEWAY);
    let first = wait_ticket(
        api.pod_metrics_history(&pod, MetricRange::Hour1)
            .expect("asked"),
    );
    assert!(!first.cached);
    let second = wait_ticket(
        api.pod_metrics_history(&pod, MetricRange::Hour1)
            .expect("asked"),
    );
    assert!(second.cached);
    assert_eq!(second.read_at, first.read_at);
    assert_eq!(second.charts, first.charts);
    api.metrics_read_again(&staging());
    let third = wait_ticket(
        api.pod_metrics_history(&pod, MetricRange::Hour1)
            .expect("asked"),
    );
    assert!(!third.cached);
}

#[test]
fn without_node_exporter_the_node_charts_are_unsupported_and_pods_still_drawn() {
    let api = ready(&PromScenario::demo().without_node_exporter(), true);
    let history = wait_ticket(
        api.node_metrics_history(&staging(), NODE, MetricRange::Hour1)
            .expect("asked"),
    );
    let ObjectBody::Charts { charts, .. } = history.body else {
        panic!("{:?}", history.body);
    };
    let unsupported: Vec<(MetricQuery, bool)> = charts
        .iter()
        .map(|(q, a)| (*q, unsupported_reason(a).is_some()))
        .collect();
    assert_eq!(
        unsupported,
        [
            (MetricQuery::CpuUsed, true),
            (MetricQuery::MemAvailable, true),
            (MetricQuery::FsFree, true),
            (MetricQuery::PodCount, false),
        ]
    );
    let reason = unsupported_reason(&charts[0].1).unwrap_or_default();
    assert!(reason.starts_with("node-exporter not scraped"), "{reason}");
}

#[test]
fn node_exporter_without_a_node_label_says_so() {
    let api = ready(&PromScenario::demo().without_node_label(), true);
    let history = wait_ticket(
        api.node_metrics_history(&staging(), NODE, MetricRange::Hour1)
            .expect("asked"),
    );
    let ObjectBody::Charts { charts, .. } = history.body else {
        panic!("{:?}", history.body);
    };
    let reason = unsupported_reason(&charts[0].1).unwrap_or_default();
    assert!(
        reason.starts_with("No node label on node-exporter series"),
        "{reason}"
    );
    assert!(reason.contains("1236 series"), "{reason}");
}

#[test]
fn without_kube_pod_owner_a_workload_is_unsupported_as_a_whole() {
    let api = ready(&PromScenario::demo().without_kube_state_metrics(), true);
    let history = wait_ticket(
        api.workload_metrics_history(
            &object(ResourceKind::Deployment, "checkout", "checkout-api"),
            MetricRange::Hour1,
        )
        .expect("asked"),
    );
    assert_eq!(
        history.body,
        ObjectBody::Unsupported {
            reason: no_pod_owner_reason("checkout-api")
        }
    );
    // The exporter rows are one per exporter; kube-state-metrics names its first missing
    // metric (restarts comes first among the tab queries).
    let rows: Vec<(Exporter, String, bool)> = api
        .metrics_source(&staging())
        .exporters
        .into_iter()
        .map(|r| (r.exporter, r.metric, r.scraped))
        .collect();
    assert_eq!(
        rows,
        [
            (
                Exporter::Cadvisor,
                "container_cpu_usage_seconds_total".to_owned(),
                true
            ),
            (
                Exporter::KubeStateMetrics,
                "kube_pod_container_status_restarts_total".to_owned(),
                false
            ),
            (
                Exporter::NodeExporter,
                "node_cpu_seconds_total".to_owned(),
                true
            ),
            (
                Exporter::Kubelet,
                "kubelet_volume_stats_used_bytes".to_owned(),
                true
            ),
        ]
    );
}

#[test]
fn a_workload_draws_its_pods_and_its_own_total() {
    let api = ready(&PromScenario::demo(), true);
    let history = wait_ticket(
        api.workload_metrics_history(
            &object(ResourceKind::Deployment, "payments", "payments-gateway"),
            MetricRange::Hour1,
        )
        .expect("asked"),
    );
    let ObjectBody::Charts {
        charts,
        totals,
        owners,
    } = history.body
    else {
        panic!("{:?}", history.body);
    };
    assert_eq!(charts.len(), 3);
    // Restarts total: 17 + 16 = 33 at the window's end (every bump before it).
    let QueryResult::Value(total) = &totals[2].1 else {
        panic!("{:?}", totals[2]);
    };
    assert_eq!(
        total.value.answer.series[0].points.last().map(|p| p.value),
        Some(33)
    );
    let (owners, pods) = owners.expect("resolved");
    assert_eq!(
        owners.owners,
        ["payments-gateway-5f8c9d7b6", "payments-gateway-66b4d7c8f"]
    );
    assert_eq!(pods.len(), 2);
}

#[test]
fn a_pending_claim_has_no_volume_and_missing_stats_are_unsupported() {
    let api = ready(&PromScenario::demo().without_volume_stats(), true);
    let pending = wait_ticket(
        api.pvc_metrics_history(
            &object(
                ResourceKind::PersistentVolumeClaim,
                "payments",
                "data-fraud-score-1",
            ),
            MetricRange::Hour1,
        )
        .expect("asked"),
    );
    assert_eq!(
        pending.body,
        ObjectBody::NoVolume {
            phase: ClaimPhase::Pending
        }
    );
    let bound = wait_ticket(
        api.pvc_metrics_history(
            &object(
                ResourceKind::PersistentVolumeClaim,
                "payments",
                "data-fraud-score-0",
            ),
            MetricRange::Hour1,
        )
        .expect("asked"),
    );
    let ObjectBody::Charts { charts, .. } = bound.body else {
        panic!("{:?}", bound.body);
    };
    assert!(
        charts
            .iter()
            .all(|(_, a)| unsupported_reason(a) == Some(NO_VOLUME_STATS))
    );
}

#[test]
fn workload_now_is_a_sum_or_no_total_naming_the_pod_without_a_sample() {
    let api = ready(&PromScenario::demo(), true);
    // checkout-api: 205m + 198m = 403m; 322 MiB + 318 MiB = 640 MiB = 671088640 bytes.
    let checkout = wait_ticket(api.workload_usage_now(&object(
        ResourceKind::Deployment,
        "checkout",
        "checkout-api",
    )));
    let WorkloadNow::Total {
        cpu_millis,
        memory_bytes,
        pods,
        ..
    } = checkout
    else {
        panic!("{checkout:?}");
    };
    assert_eq!((cpu_millis, memory_bytes, pods), (403, 671_088_640, 2));
    let fraud = wait_ticket(api.workload_usage_now(&object(
        ResourceKind::StatefulSet,
        "payments",
        "fraud-score",
    )));
    let WorkloadNow::NoTotal {
        missing,
        missing_phase,
        per_pod,
    } = fraud
    else {
        panic!("{fraud:?}");
    };
    assert_eq!(missing, "fraud-score-1");
    assert_eq!(missing_phase, PodPhase::Pending);
    assert_eq!(per_pod.len(), 1);
}

#[test]
fn node_now_without_a_sample_or_a_metrics_server_stays_unknown() {
    let api = ready(&PromScenario::demo(), true);
    let joined = wait_ticket(api.node_usage_now(&staging(), "ip-10-4-1-90.example.internal"));
    assert_eq!(joined, NodeNow::NoSample);
    let none = ready(&PromScenario::demo(), false);
    let unknown = wait_ticket(none.node_usage_now(&staging(), NODE));
    assert_eq!(unknown, NodeNow::NoMetricsServer);
}
