//! The service proxy, the range query and the proxy failure classification (Wave 16 phase 0).
//!
//! Provenance:
//! - Range limits: `derived` from `kubecortex-registry/src/extensions/providers.rs:37-45` (range 5 min
//!   to 7 d, step at least 15 s, `step = max(15, ceil(range / 250))`, so at most 250 steps; at most
//!   8 series). The query parameters `query`, `start`, `end`, `step` (step in "float number of
//!   seconds") are `derived` from the Prometheus HTTP API page (read 2026-12-01).
//! - The Kubernetes `Status` object (`kind: Status`, `status: Failure`, `message`, `reason`,
//!   `details`, `code`) and the reasons `Forbidden` (403), `Unauthorized` (401) and `NotFound` (404)
//!   are `derived` from the Kubernetes API conventions
//!   (`kubernetes/community` `contributors/devel/sig-architecture/api-conventions.md`, read
//!   2026-12-01).
//! - The API server's own wording when its service proxy cannot reach the pod ("error trying to
//!   reach service: dial tcp ...") and when a Service has no ready endpoints ("no endpoints
//!   available for service") is not on the pages read: those cases are **`pending`** until
//!   observed on a real cluster. So is a kube-rbac-proxy's plain-text 401/403 body.
//! - A Prometheus 503 on a query timeout carries its own envelope: `derived` from the Prometheus
//!   page ("`503 Service Unavailable` when queries time out or abort"; envelope as above).

use super::transport::{
    classify_response, escape_label_value, quote_meta, range_query_path, ProxyFailure, RangeError,
    RangeRequest, BODY_LIMIT,
};
use super::{instant_query, range_query, PrometheusError};
use crate::test_support::fake_api_raw;
use serde_json::{json, Value};

fn status(code: u16, reason: &str, message: &str) -> Vec<u8> {
    json!({ "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
            "message": message, "reason": reason, "code": code })
    .to_string()
    .into_bytes()
}

#[test]
fn rbac_forbidden_is_proxy_forbidden() {
    // derived: a 403 Status with reason Forbidden is the API server refusing `services/proxy`.
    let body = status(
        403,
        "Forbidden",
        "services \"prometheus-k8s:9090\" is forbidden: User \"dev@example.com\" cannot get resource \"services/proxy\" in API group \"\" in the namespace \"monitoring\"",
    );
    assert!(matches!(
        classify_response(403, &body),
        Err(PrometheusError::Proxy(ProxyFailure::Forbidden { .. }))
    ));
}

#[test]
fn an_unauthorized_status_is_the_api_server_refusing_credentials() {
    // derived: 401 Status, reason Unauthorized, from the API server itself.
    let body = status(401, "Unauthorized", "Unauthorized");
    assert!(matches!(
        classify_response(401, &body),
        Err(PrometheusError::Proxy(
            ProxyFailure::ApiServerUnauthorized { .. }
        ))
    ));
}

#[test]
fn a_missing_service_is_not_found() {
    let body = status(404, "NotFound", "services \"prometheus\" not found");
    assert!(matches!(
        classify_response(404, &body),
        Err(PrometheusError::Proxy(ProxyFailure::ServiceNotFound { .. }))
    ));
}

#[test]
fn a_plain_401_or_403_is_the_auth_proxy_behind_the_service() {
    // pending (kube-rbac-proxy wording not observed): a 401 or 403 that is not a Kubernetes
    // Status object came from behind the proxy, not from the API server.
    assert_eq!(
        classify_response(401, b"Unauthorized\n"),
        Err(PrometheusError::Proxy(ProxyFailure::BackendAuthRefused {
            status: 401
        }))
    );
    assert_eq!(
        classify_response(
            403,
            b"Forbidden (user=system:serviceaccount:dev:viewer, verb=get, resource=, subresource=)"
        ),
        Err(PrometheusError::Proxy(ProxyFailure::BackendAuthRefused {
            status: 403
        }))
    );
}

#[test]
fn the_control_plane_cannot_reach_the_pod() {
    // pending: the API server's wording when its dial to the pod fails is not documented on the
    // pages read; these bodies are the shapes reported for an i/o timeout, a refused connection
    // and no route, and must be confirmed by a recording.
    for message in [
        "error trying to reach service: dial tcp 10.244.3.17:9090: i/o timeout",
        "error trying to reach service: dial tcp 10.244.3.17:9090: connect: connection refused",
        "error trying to reach service: dial tcp 10.244.3.17:9090: connect: no route to host",
    ] {
        for code in [503, 500] {
            let reason = if code == 503 {
                "ServiceUnavailable"
            } else {
                "InternalError"
            };
            match classify_response(code, &status(code, reason, message)) {
                Err(PrometheusError::Proxy(ProxyFailure::ControlPlaneCannotReach { detail })) => {
                    assert_eq!(detail, message);
                }
                other => panic!("{code} {message}: {other:?}"),
            }
        }
    }
}

#[test]
fn no_ready_endpoints_is_its_own_failure() {
    // pending: wording not documented on the pages read.
    let body = status(
        503,
        "ServiceUnavailable",
        "no endpoints available for service \"prometheus-k8s:9090\"",
    );
    assert!(matches!(
        classify_response(503, &body),
        Err(PrometheusError::Proxy(ProxyFailure::NoEndpoints { .. }))
    ));
}

#[test]
fn a_prometheus_envelope_is_prometheus_even_on_a_503() {
    // derived: Prometheus answers a query timeout with 503 and its own envelope. That is a query
    // error from Prometheus, which is reachable; it must not read as "cannot reach".
    let body = json!({ "status": "error", "errorType": "timeout", "error": "query timed out in expression evaluation" })
        .to_string()
        .into_bytes();
    let value = classify_response(503, &body).expect("an envelope is passed on to the parser");
    assert_eq!(value["errorType"], "timeout");
    // And a 422 with `execution`, the same.
    let body = json!({ "status": "error", "errorType": "execution", "error": "many-to-many matching not allowed" })
        .to_string()
        .into_bytes();
    assert!(classify_response(422, &body).is_ok());
}

#[test]
fn other_bodies_are_unexpected_or_not_json() {
    assert_eq!(
        classify_response(200, b"<html>"),
        Err(PrometheusError::NotJson)
    );
    match classify_response(502, b"Bad Gateway") {
        Err(PrometheusError::Proxy(ProxyFailure::Unexpected { status, detail })) => {
            assert_eq!(status, 502);
            assert_eq!(detail, "Bad Gateway");
        }
        other => panic!("{other:?}"),
    }
    // A long body is cut in the message (300 characters), never echoed whole.
    let long = "x".repeat(1000);
    match classify_response(502, long.as_bytes()) {
        Err(PrometheusError::Proxy(ProxyFailure::Unexpected { detail, .. })) => {
            assert_eq!(detail.chars().count(), 301); // 300 and an ellipsis
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn range_limits_are_the_providers_limits() {
    // 1 h from 1_700_000_000 with a 15 s step: 3600 / 15 = 240 steps, allowed.
    assert!(RangeRequest::new(1_700_000_000, 1_700_003_600, 15).is_ok());
    // 7 d with step 2420: 604800 / 2420 = 249.9, ceil 250 steps, allowed (the 7 d step).
    assert!(RangeRequest::new(0, 604_800, 2420).is_ok());
    // 7 d with step 2419: ceil(604800 / 2419) = 251 (2419 * 250 = 604750 < 604800), refused.
    assert_eq!(
        RangeRequest::new(0, 604_800, 2419),
        Err(RangeError::TooManyPoints { points: 251 })
    );
    // 299 s is under the 5 minute floor; 604801 s over the 7 day ceiling.
    assert_eq!(
        RangeRequest::new(1, 300, 15),
        Err(RangeError::TooShort { seconds: 299 })
    );
    assert_eq!(
        RangeRequest::new(0, 604_801, 3000),
        Err(RangeError::TooLong { seconds: 604_801 })
    );
    // A 14 s step is under the 15 s floor.
    assert_eq!(
        RangeRequest::new(0, 3600, 14),
        Err(RangeError::StepTooSmall { step: 14 })
    );
    assert_eq!(
        RangeRequest::new(10, 5, 15),
        Err(RangeError::EndBeforeStart)
    );
}

#[test]
fn the_range_path_goes_through_the_service_proxy() {
    let range = RangeRequest::new(1_700_000_000, 1_700_003_600, 15).unwrap();
    assert_eq!(
        range_query_path("monitoring", "prometheus-k8s", 9090, "up", &range),
        "/api/v1/namespaces/monitoring/services/prometheus-k8s:9090/proxy/api/v1/query_range?query=up&start=1700000000&end=1700003600&step=15"
    );
}

#[test]
fn label_values_are_escaped_like_the_provider_templates() {
    // providers render: a backslash and a double quote get a backslash.
    assert_eq!(escape_label_value("web-0"), Some("web-0".to_owned()));
    assert_eq!(
        escape_label_value("a\"b\\c"),
        Some("a\\\"b\\\\c".to_owned())
    );
    // A control character cannot be carried in a label value we send: refused, not sent.
    assert_eq!(escape_label_value("a\nb"), None);
    assert_eq!(escape_label_value("a\u{7f}b"), None);
    // Inside a regex matcher the value is first quoted as Go's regexp.QuoteMeta does.
    assert_eq!(quote_meta("web.0+(x)"), "web\\.0\\+\\(x\\)");
}

#[tokio::test]
async fn a_query_reaches_prometheus_through_the_proxy() {
    let (client, seen) = fake_api_raw(|_| {
        (
            200,
            json!({ "status": "success", "data": { "resultType": "vector", "result": [
                { "metric": { "pod": "web-0" }, "value": [1.0, "0.25"] } ] } }),
        )
    });
    let answer = instant_query(&client, "monitoring", "prometheus-k8s", 9090, "up")
        .await
        .unwrap();
    assert_eq!(answer.samples[0].value.as_str(), "0.25");
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen[0].path,
        "/api/v1/namespaces/monitoring/services/prometheus-k8s:9090/proxy/api/v1/query"
    );
    assert_eq!(seen[0].query, "query=up");
}

#[tokio::test]
async fn a_proxy_failure_is_typed_end_to_end() {
    let (client, _) = fake_api_raw(|_| {
        (
            503,
            json!({ "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 503,
                    "reason": "ServiceUnavailable",
                    "message": "error trying to reach service: dial tcp 10.244.3.17:9090: i/o timeout" }),
        )
    });
    let range = RangeRequest::new(1_700_000_000, 1_700_003_600, 15).unwrap();
    let result = range_query(&client, "monitoring", "prometheus-k8s", 9090, "up", &range).await;
    assert!(matches!(
        result,
        Err(PrometheusError::Proxy(
            ProxyFailure::ControlPlaneCannotReach { .. }
        ))
    ));
}

#[tokio::test]
async fn a_body_over_four_mebibytes_is_refused() {
    // 4 MiB = 4 * 1024 * 1024 = 4_194_304 bytes; the padding alone is 4_194_305.
    assert_eq!(BODY_LIMIT, 4_194_304);
    let pad = "x".repeat(4_194_305);
    let (client, _) = fake_api_raw(move |_| {
        (
            200,
            json!({ "status": "success", "pad": pad, "data": { "resultType": "vector", "result": [] } }),
        )
    });
    let result = instant_query(&client, "m", "p", 9090, "up").await;
    assert_eq!(
        result,
        Err(PrometheusError::BodyTooLarge { limit: 4_194_304 })
    );
}

#[tokio::test]
async fn a_forbidden_service_list_is_not_none_found() {
    let (client, _) = fake_api_raw(|_| {
        (
            403,
            json!({ "kind": "Status", "apiVersion": "v1", "status": "Failure", "code": 403,
                    "reason": "Forbidden",
                    "message": "services is forbidden: User \"dev@example.com\" cannot list resource \"services\" in API group \"\" at the cluster scope" }),
        )
    });
    let result = super::discover(&client).await;
    assert!(
        matches!(result, Err(PrometheusError::ServiceListForbidden(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_failed_service_list_is_not_none_found_either() {
    let (client, _) = fake_api_raw(|_| (500, Value::String("boom".into())));
    let result = super::discover(&client).await;
    assert!(
        matches!(result, Err(PrometheusError::ServiceListFailed(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn an_empty_service_list_is_none_found() {
    let (client, _) = fake_api_raw(|_| {
        (
            200,
            json!({ "kind": "ServiceList", "apiVersion": "v1", "metadata": {}, "items": [] }),
        )
    });
    assert_eq!(super::discover(&client).await, Ok(vec![]));
}

#[test]
fn a_raw_proxy_answer_hands_back_2xx_unparsed_and_classifies_the_rest_like_prometheus() {
    // derived: Wave 40 (OpenCost): the body of a 2xx is not parsed here, so a number a float cannot
    // hold (1e999) reaches the caller as text; a failing answer is classified as for Prometheus: a
    // 403 `Status` is the API server (RBAC), a plain-text 403 is the service's own auth proxy, and
    // another failing JSON body is Unexpected, whatever its shape.
    use super::transport::classify_raw;
    assert_eq!(
        classify_raw(200, br#"{"code":200,"data":[{"a":{"cpuCost":1e999}}]}"#),
        Ok(())
    );
    let forbidden = status(403, "Forbidden", "services \"oc:9003\" is forbidden");
    assert!(matches!(
        classify_raw(403, &forbidden),
        Err(PrometheusError::Proxy(ProxyFailure::Forbidden { .. }))
    ));
    assert!(matches!(
        classify_raw(403, b"denied"),
        Err(PrometheusError::Proxy(ProxyFailure::BackendAuthRefused {
            status: 403
        }))
    ));
    assert!(matches!(
        classify_raw(500, br#"{"code":500,"message":"boom"}"#),
        Err(PrometheusError::Proxy(ProxyFailure::Unexpected {
            status: 500,
            ..
        }))
    ));
    assert!(matches!(
        classify_raw(500, br#"{"status":"success","data":{}}"#),
        Err(PrometheusError::Proxy(ProxyFailure::Unexpected {
            status: 500,
            ..
        }))
    ));
}
