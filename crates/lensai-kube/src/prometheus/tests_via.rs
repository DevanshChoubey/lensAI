//! Build information, the transport-neutral paths and [`Via::Proxy`] end to end (Wave 16
//! phase 1).
//!
//! Provenance:
//! - `/api/v1/status/buildinfo` and its answer (`{"status":"success","data":{"version":...,
//!   "revision":...,"branch":...}}`) are `derived` from the Prometheus HTTP API page, "Build
//!   information" (https://prometheus.io/docs/prometheus/latest/querying/api/, read 2026-12-01).
//!   The envelope (`status`, `errorType`, `error`) is `derived` from the same page.
//! - The proxy path (`/api/v1/namespaces/<ns>/services/<svc>:<port>/proxy/<path>`) is `derived`
//!   from the plan's decision 1 (`docs/plans/wave-16.md`) and the Kubernetes API reference for
//!   the `services/proxy` subresource.
//! - The port-forward transport ([`super::get_forwarded`]) needs a kubelet stream and is not
//!   exercised here: **`pending`** a recording or the kind e2e (plan open item 6).

use super::{
    build_info, instant, instant_query_suffix, parse_buildinfo, proxied_path, range,
    range_query_suffix, BuildInfo, PrometheusError, ProxyFailure, RangeRequest, Via,
    BUILDINFO_PATH,
};
use crate::test_support::fake_api_raw;
use serde_json::json;

#[test]
fn buildinfo_reads_the_version_from_the_envelope() {
    // derived: the page's example answer carries `data.version` "2.13.1".
    let body = json!({ "status": "success", "data": {
        "version": "2.13.1", "revision": "cb7cbad", "branch": "master" } });
    assert_eq!(
        parse_buildinfo(&body),
        Ok(BuildInfo {
            version: Some("2.13.1".to_owned())
        })
    );
    // A success without a version is still Prometheus: the version is simply unknown.
    let bare = json!({ "status": "success", "data": {} });
    assert_eq!(parse_buildinfo(&bare), Ok(BuildInfo { version: None }));
}

#[test]
fn buildinfo_that_is_not_an_envelope_is_not_prometheus() {
    // derived: every Prometheus API answer is the envelope; JSON without `status` came from
    // something else behind the Service (a wrong port).
    assert_eq!(
        parse_buildinfo(&json!({ "hello": "world" })),
        Err(PrometheusError::NotPrometheus)
    );
    let refused = json!({ "status": "error", "errorType": "bad_data", "error": "no" });
    assert_eq!(
        parse_buildinfo(&refused),
        Err(PrometheusError::Query {
            error_type: "bad_data".to_owned(),
            error: "no".to_owned()
        })
    );
}

#[test]
fn suffixes_are_prometheus_paths_and_the_proxy_prefixes_them() {
    // derived: the query parameters are `query`, `start`, `end`, `step`; percent-encoding as
    // `encode_query` (phase 0) does it: `{` %7B, `=` %3D, `"` %22, `}` %7D.
    assert_eq!(BUILDINFO_PATH, "/api/v1/status/buildinfo");
    assert_eq!(
        instant_query_suffix("up{job=\"x\"}"),
        "/api/v1/query?query=up%7Bjob%3D%22x%22%7D"
    );
    let r = RangeRequest::new(1_700_000_000, 1_700_003_600, 15).unwrap();
    assert_eq!(
        range_query_suffix("up", &r),
        "/api/v1/query_range?query=up&start=1700000000&end=1700003600&step=15"
    );
    assert_eq!(
        proxied_path("monitoring", "kube-prom-prometheus", 9090, BUILDINFO_PATH),
        "/api/v1/namespaces/monitoring/services/kube-prom-prometheus:9090/proxy/api/v1/status/buildinfo"
    );
}

#[tokio::test]
async fn via_proxy_asks_the_api_server_for_buildinfo_and_queries() {
    let (client, seen) = fake_api_raw(|seen| {
        if seen.path.ends_with("/status/buildinfo") {
            (
                200,
                json!({ "status": "success", "data": { "version": "2.53.1" } }),
            )
        } else if seen.path.ends_with("/query_range") {
            (
                200,
                json!({ "status": "success", "data": { "resultType": "matrix", "result": [] } }),
            )
        } else {
            (
                200,
                json!({ "status": "success", "data": { "resultType": "vector", "result": [] } }),
            )
        }
    });
    let via = Via::Proxy {
        client: &client,
        namespace: "monitoring",
        service: "kube-prom-prometheus",
        port: 9090,
    };
    let info = build_info(via).await.unwrap();
    assert_eq!(info.version.as_deref(), Some("2.53.1"));
    instant(via, "up").await.unwrap();
    let r = RangeRequest::new(1_700_000_000, 1_700_003_600, 15).unwrap();
    let answer = range(via, "up", &r).await.unwrap();
    assert!(answer.series.is_empty());
    let seen = seen.lock().unwrap();
    let base = "/api/v1/namespaces/monitoring/services/kube-prom-prometheus:9090/proxy/api/v1";
    assert_eq!(seen[0].path, format!("{base}/status/buildinfo"));
    assert_eq!(seen[1].path, format!("{base}/query"));
    assert_eq!(seen[2].path, format!("{base}/query_range"));
}

#[tokio::test]
async fn a_forbidden_buildinfo_is_typed() {
    // derived: a 403 Status with reason Forbidden (the API conventions) is the API server
    // refusing `services/proxy`.
    let (client, _) = fake_api_raw(|_| {
        (
            403,
            json!({ "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 403,
                    "reason": "Forbidden", "message": "forbidden" }),
        )
    });
    let via = Via::Proxy {
        client: &client,
        namespace: "monitoring",
        service: "kube-prom-prometheus",
        port: 9090,
    };
    assert!(matches!(
        build_info(via).await,
        Err(PrometheusError::Proxy(ProxyFailure::Forbidden { .. }))
    ));
}
