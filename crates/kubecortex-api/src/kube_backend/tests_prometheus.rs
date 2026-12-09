//! The source check against an API server that never answers (the real timing of a control plane
//! that cannot reach the Prometheus pod).
//!
//! Provenance: `observed` on a real EKS cluster with Calico (owner report, 2026-12-01): the
//! service proxy gave no answer, the API server's own `dial tcp ...: i/o timeout` came after about
//! 30 s, later than KubeCortex AI's 10 s `QUERY_TIMEOUT`. The tests use a fake API server whose proxy
//! route hangs and a paused clock, so the 10 s run out at once.

use super::prometheus::{ForwardMemory, RangeAsk, check, query_range};
use super::test_support::FixedClock;
use kubecortex_core::{
    ContextId, MetricQuery, MetricRange, MetricTarget, MetricsSourceStatus, MetricsTransport,
    PortForwardAccess, PrometheusEndpoint, PrometheusFlavour, QueryResult,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::prometheus::QUERY_TIMEOUT;
use kubecortex_kube::test_support::{fake_api, fake_api_stalling};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const REVIEW_PATH: &str = "/apis/authorization.k8s.io/v1/selfsubjectaccessreviews";

fn endpoint() -> PrometheusEndpoint {
    PrometheusEndpoint {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
        external: None,
    }
}

/// The check on `staging-eu` whose proxy route hangs and whose `pods/portforward` review is
/// `allowed`; with the time it took (on the paused clock) and the paths the API server saw.
async fn check_with_hanging_proxy(allowed: bool) -> (MetricsSourceStatus, Duration, Vec<String>) {
    let (client, seen) = fake_api_stalling(move |request| {
        if request.path == REVIEW_PATH {
            Some((
                201,
                json!({ "apiVersion": "authorization.k8s.io/v1", "kind": "SelfSubjectAccessReview",
                        "metadata": {}, "spec": {}, "status": { "allowed": allowed } }),
            ))
        } else {
            None
        }
    });
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    let started = Instant::now();
    let result = check(
        cache,
        Arc::new(FixedClock),
        ForwardMemory::default(),
        &ContextId("staging-eu".to_owned()),
        endpoint(),
    )
    .await;
    let waited = started.elapsed();
    let QueryResult::Value(snapshot) = result else {
        panic!("the check should end in a state, not an error: {result:?}");
    };
    let paths = seen.lock().map_or_else(
        |_| Vec::new(),
        |s| s.iter().map(|r| r.path.clone()).collect(),
    );
    (snapshot.value.status, waited, paths)
}

#[tokio::test(start_paused = true)]
async fn no_answer_in_the_limit_offers_port_forward_when_the_review_allows_it() {
    let (status, waited, paths) = check_with_hanging_proxy(true).await;
    assert_eq!(
        status,
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: QUERY_TIMEOUT.as_secs(),
            port_forward: PortForwardAccess::Allowed,
        }
    );
    assert!(status.offers_port_forward());
    // The API server never answered, so the check ended at KubeCortex AI's own limit.
    assert!(waited >= QUERY_TIMEOUT && waited < QUERY_TIMEOUT + Duration::from_secs(1));
    assert!(paths.iter().any(|p| p == REVIEW_PATH), "{paths:?}");
}

#[tokio::test(start_paused = true)]
async fn no_answer_in_the_limit_does_not_offer_port_forward_when_the_review_denies_it() {
    let (status, _, _) = check_with_hanging_proxy(false).await;
    assert_eq!(
        status,
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: QUERY_TIMEOUT.as_secs(),
            port_forward: PortForwardAccess::Denied,
        }
    );
    assert!(!status.offers_port_forward());
}

/// A node's CPU from a Prometheus that has node-exporter series with a `node` label only when
/// `labelled`; with the queries it was sent.
async fn node_cpu(labelled: bool) -> (Option<i64>, Vec<String>) {
    let (client, seen) = fake_api(move |request| {
        let by_pod = request.query.contains("kube_pod_info");
        let result = if labelled == by_pod {
            json!([])
        } else {
            json!([{ "metric": {}, "values": [[1_800_000_000, "1.5"]] }])
        };
        json!({ "status": "success", "data": { "resultType": "matrix", "result": result } })
    });
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    let result = query_range(
        cache,
        Arc::new(FixedClock),
        ForwardMemory::default(),
        &ContextId("staging-eu".to_owned()),
        endpoint(),
        RangeAsk {
            query: MetricQuery::CpuUsed,
            target: MetricTarget::Node("node-a1".to_owned()),
            range: MetricRange::Hour1,
        },
    )
    .await;
    let QueryResult::Value(reply) = result else {
        panic!("{result:?}");
    };
    let value = reply.value.answer.series.first();
    let value = value.and_then(|s| s.points.first()).map(|p| p.value);
    let queries = seen.lock().map_or_else(
        |_| Vec::new(),
        |s| s.iter().map(|r| r.query.clone()).collect(),
    );
    (value, queries)
}

// provenance: derived. 1.5 cores is 1500 millicores. kube-prometheus-stack's node-exporter series
// have no `node` label, so the first answer is empty and the chart is asked for by pod.
#[tokio::test]
async fn a_node_chart_without_node_labels_is_read_by_the_exporters_pod() {
    let (value, queries) = node_cpu(false).await;
    assert_eq!(value, Some(1500));
    assert_eq!(queries.len(), 2);
    let (value, queries) = node_cpu(true).await;
    assert_eq!(value, Some(1500));
    assert_eq!(queries.len(), 1, "the label answers: nothing more is asked");
}
