//! The fixture's phase 2 answers (Wave 17). Expected values are derived by hand from the
//! fixture's scripted levels (all with no wobble), never copied from an engine run.

use crate::{ClusterBackend, FixtureBackend, PromScenario};
use kubecortex_core::{
    ContextId, MetricQuery, MetricRange, MetricTarget, MetricsTransport, ObjectRef, PodOwnerKind,
    PrometheusEndpoint, PrometheusFlavour, QueryResult, ResourceKind, WorkloadOwners,
};

fn staging() -> ContextId {
    ContextId("staging-eu".into())
}

fn endpoint() -> PrometheusEndpoint {
    PrometheusEndpoint {
        namespace: "monitoring".into(),
        service: "kube-prom-prometheus".into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
        external: None,
    }
}

fn object(kind: ResourceKind, namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: Some(namespace.into()),
        kind,
        name: name.into(),
    }
}

async fn history(query: MetricQuery, target: MetricTarget) -> Option<crate::metrics::MetricAnswer> {
    let backend = FixtureBackend::demo_with_prometheus(Some(&PromScenario::demo()), true);
    match backend
        .prometheus_query_range(&staging(), endpoint(), query, target, MetricRange::Hour1)
        .await
    {
        QueryResult::Value(reply) => Some(reply.value.answer),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

fn latest(answer: &crate::metrics::MetricAnswer, label: &str, value: &str) -> Option<i64> {
    answer
        .series
        .iter()
        .find(|s| s.labels.get(label).map(String::as_str) == Some(value))
        .and_then(|s| s.points.last())
        .map(|p| p.value)
}

fn owners(kind: ResourceKind, ns: &str, name: &str, k: PodOwnerKind, o: &[&str]) -> WorkloadOwners {
    WorkloadOwners {
        workload: object(kind, ns, name),
        owner_kind: k,
        owners: o.iter().map(|s| (*s).to_owned()).collect(),
    }
}

#[tokio::test]
async fn workload_pods_come_from_kube_pod_owner_never_from_a_name_prefix() {
    // checkout-api's owners are its two ReplicaSets. The canary pod
    // (checkout-api-canary-5b7d9c-q8zt1) starts with the same name but is owned by
    // checkout-api-canary-5b7d9c; checkout-api-5d6c7b8a9-zz1kq is owned by a ReplicaSet that
    // is not among the owners. Both have CPU series; neither may be drawn.
    let o = owners(
        ResourceKind::Deployment,
        "checkout",
        "checkout-api",
        PodOwnerKind::ReplicaSet,
        &["checkout-api-6c8d4b7f2", "checkout-api-7d9f8c6b5"],
    );
    let answer = history(MetricQuery::CpuUsage, MetricTarget::WorkloadPods(o))
        .await
        .expect("answered");
    let pods: Vec<&str> = answer
        .series
        .iter()
        .filter_map(|s| s.labels.get("pod").map(String::as_str))
        .collect();
    assert_eq!(
        pods,
        [
            "checkout-api-7d9f8c6b5-2xkqp",
            "checkout-api-7d9f8c6b5-9wq4m"
        ]
    );
}

#[tokio::test]
async fn the_workload_total_is_its_own_series() {
    // payments-gateway's two pods restarted 17 and 16 times, every bump before the window's
    // end (the last at 2 min + 16 x 170 s = 2840 s ago), so the total at the end is
    // 17 + 16 = 33, one series with no pod label.
    let o = owners(
        ResourceKind::Deployment,
        "payments",
        "payments-gateway",
        PodOwnerKind::ReplicaSet,
        &["payments-gateway-5f8c9d7b6", "payments-gateway-66b4d7c8f"],
    );
    let answer = history(MetricQuery::Restarts, MetricTarget::WorkloadTotal(o))
        .await
        .expect("answered");
    assert_eq!(answer.series.len(), 1);
    assert!(answer.series[0].labels.is_empty());
    assert_eq!(answer.series[0].points.last().map(|p| p.value), Some(33));
}

#[tokio::test]
async fn a_pending_pod_has_no_series_on_its_statefulset() {
    let o = owners(
        ResourceKind::StatefulSet,
        "payments",
        "fraud-score",
        PodOwnerKind::StatefulSet,
        &["fraud-score"],
    );
    let answer = history(MetricQuery::MemoryWorkingSet, MetricTarget::WorkloadPods(o))
        .await
        .expect("answered");
    // fraud-score-0 is scripted at 1100 MiB = 1100 x 1048576 = 1153433600 bytes.
    assert_eq!(latest(&answer, "pod", "fraud-score-0"), Some(1_153_433_600));
    assert_eq!(latest(&answer, "pod", "fraud-score-1"), None);
}

#[tokio::test]
async fn node_filesystem_free_has_one_series_per_mountpoint() {
    // ip-10-4-2-57: "/" 41 GiB + 330 MiB = 44023414784 + 346030080 = 44369444864 bytes;
    // "/var/lib/kubelet" 18 GiB + 900 MiB = 19327352832 + 943718400 = 20271071232 bytes.
    let answer = history(
        MetricQuery::FsFree,
        MetricTarget::Node("ip-10-4-2-57.example.internal".into()),
    )
    .await
    .expect("answered");
    assert_eq!(answer.series.len(), 2);
    assert_eq!(latest(&answer, "mountpoint", "/"), Some(44_369_444_864));
    assert_eq!(
        latest(&answer, "mountpoint", "/var/lib/kubelet"),
        Some(20_271_071_232)
    );
}

#[tokio::test]
async fn pod_network_is_per_interface_and_filesystem_io_is_one_pod_series() {
    let pod = MetricTarget::Pod(object(
        ResourceKind::Pod,
        "payments",
        "payments-gateway-66b4d7c8f-lm5sd",
    ));
    // 419 KiB/s = 419 x 1024 = 429056 B/s; 50 KiB/s = 51200 B/s.
    let rx = history(MetricQuery::NetRx, pod.clone())
        .await
        .expect("answered");
    assert_eq!(latest(&rx, "interface", "eth0"), Some(429_056));
    let write = history(MetricQuery::PodFsWrite, pod)
        .await
        .expect("answered");
    assert_eq!(write.series.len(), 1);
    assert!(write.series[0].labels.is_empty());
    assert_eq!(write.series[0].points.last().map(|p| p.value), Some(51_200));
}

#[tokio::test]
async fn claims_and_workloads_come_from_the_api_facts() {
    let backend = FixtureBackend::demo_with_prometheus(Some(&PromScenario::demo()), true);
    let pending = backend
        .pvc_facts(&object(
            ResourceKind::PersistentVolumeClaim,
            "payments",
            "data-fraud-score-1",
        ))
        .await;
    let QueryResult::Value(f) = pending else {
        panic!("{pending:?}");
    };
    assert_eq!(f.value.phase, kubecortex_core::ClaimPhase::Pending);
    assert_eq!(f.value.volume, None);
    let ds = backend
        .workload_pods(&object(
            ResourceKind::DaemonSet,
            "monitoring",
            "node-exporter",
        ))
        .await;
    let QueryResult::Value(r) = ds else {
        panic!("{ds:?}");
    };
    assert_eq!(r.value.pods.len(), 4);
}
