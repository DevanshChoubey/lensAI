//! Source checks: how a failed check and a failed query are reported (Wave 16 phase 1).
//! Provenance: derived from the plan's owner decisions (docs/plans/wave-16.md, 2026-12-01) and
//! the error meanings documented on `kubecortex_kube::prometheus::PrometheusError`.

use kubecortex_core::{
    MetricsSourceStatus, MetricsTransport, PortForwardAccess, PrometheusFlavour, QueryErrorKind,
    Target, UnreachableCause,
};
use kubecortex_kube::prometheus::{self as prom, PrometheusError, ProxyFailure};

use super::convert::FailureVerdict;
use super::source::{candidate, check_failure, query_failure, wants_port_forward_review};

fn target() -> Target {
    Target {
        context: kubecortex_core::ContextId("staging-eu".to_owned()),
        namespace: Some("monitoring".to_owned()),
        kind: "Prometheus".to_owned(),
        name: Some("prometheus-k8s".to_owned()),
    }
}

#[test]
fn only_a_forbidden_proxy_and_an_unreachable_pod_ask_the_access_review() {
    let forbidden = PrometheusError::Proxy(ProxyFailure::Forbidden {
        message: "services \"prometheus-k8s:9090\" is forbidden".to_owned(),
    });
    let cannot = PrometheusError::Proxy(ProxyFailure::ControlPlaneCannotReach {
        detail: "dial tcp 10.0.0.9:9090: i/o timeout".to_owned(),
    });
    let refused = PrometheusError::Proxy(ProxyFailure::BackendAuthRefused { status: 403 });
    assert!(wants_port_forward_review(
        &forbidden,
        MetricsTransport::ServiceProxy
    ));
    assert!(wants_port_forward_review(
        &cannot,
        MetricsTransport::ServiceProxy
    ));
    assert!(!wants_port_forward_review(
        &refused,
        MetricsTransport::ServiceProxy
    ));
    assert!(!wants_port_forward_review(
        &PrometheusError::NotPrometheus,
        MetricsTransport::ServiceProxy
    ));
}

#[test]
fn a_port_that_is_not_prometheus_is_the_wrong_port_state() {
    for error in [PrometheusError::NotJson, PrometheusError::NotPrometheus] {
        let FailureVerdict::Source(MetricsSourceStatus::Unreachable { cause, .. }) = check_failure(
            &error,
            PortForwardAccess::NotChecked,
            MetricsTransport::ServiceProxy,
        ) else {
            panic!("{error:?} is unreachable");
        };
        assert_eq!(cause, UnreachableCause::NotPrometheus);
    }
}

/// A plain 404 through the proxy (not the API server's `Status`, which is `ServiceNotFound`)
/// came from whatever listens on the port, so it is the wrong-port state too; any other
/// unexpected status names the HTTP code.
#[test]
fn a_plain_404_through_the_proxy_is_the_wrong_port_state() {
    let not_found = PrometheusError::Proxy(ProxyFailure::Unexpected {
        status: 404,
        detail: "404 page not found".to_owned(),
    });
    assert_eq!(
        check_failure(
            &not_found,
            PortForwardAccess::NotChecked,
            MetricsTransport::ServiceProxy
        ),
        FailureVerdict::Source(MetricsSourceStatus::Unreachable {
            cause: UnreachableCause::NotPrometheus,
            detail: "HTTP 404: 404 page not found".to_owned(),
        })
    );
}

#[test]
fn a_forbidden_proxy_carries_the_review_answer() {
    let error = PrometheusError::Proxy(ProxyFailure::Forbidden {
        message: "no services/proxy".to_owned(),
    });
    let FailureVerdict::Source(status) = check_failure(
        &error,
        PortForwardAccess::Allowed,
        MetricsTransport::ServiceProxy,
    ) else {
        panic!("a forbidden proxy is a source state");
    };
    assert_eq!(
        status,
        MetricsSourceStatus::ProxyForbidden {
            detail: "no services/proxy".to_owned(),
            port_forward: PortForwardAccess::Allowed,
        }
    );
    assert!(status.offers_port_forward());
}

#[test]
fn refused_credentials_are_the_context_sign_in_not_the_source() {
    let error = PrometheusError::Proxy(ProxyFailure::ApiServerUnauthorized {
        message: "Unauthorized".to_owned(),
    });
    assert!(matches!(
        check_failure(
            &error,
            PortForwardAccess::NotChecked,
            MetricsTransport::ServiceProxy
        ),
        FailureVerdict::ContextAuthExpired { .. }
    ));
    assert_eq!(
        query_failure(&error, target()).kind,
        QueryErrorKind::AuthExpired
    );
}

#[test]
fn a_broken_port_forward_is_unreachable_other_naming_it() {
    let error = PrometheusError::Forward("pod prometheus-k8s-0 is gone".to_owned());
    let FailureVerdict::Source(MetricsSourceStatus::Unreachable { cause, detail }) = check_failure(
        &error,
        PortForwardAccess::Allowed,
        MetricsTransport::ServiceProxy,
    ) else {
        panic!("unreachable");
    };
    assert_eq!(cause, UnreachableCause::Other);
    assert!(detail.contains("prometheus-k8s-0"), "{detail}");
}

#[test]
fn query_failures_keep_their_kind() {
    let forbidden = PrometheusError::Proxy(ProxyFailure::Forbidden {
        message: "no".to_owned(),
    });
    assert_eq!(
        query_failure(&forbidden, target()).kind,
        QueryErrorKind::Forbidden
    );
    let transport = PrometheusError::Transport("connection reset".to_owned());
    assert_eq!(
        query_failure(&transport, target()).kind,
        QueryErrorKind::ConnectionFailed
    );
    let timeout = PrometheusError::Timeout { seconds: 10 };
    let error = query_failure(&timeout, target());
    assert_eq!(error.kind, QueryErrorKind::Other);
    assert!(error.message.contains("10 s"), "{}", error.message);
}

#[test]
fn candidates_keep_their_service_and_flavour() {
    let found = prom::PrometheusCandidate {
        namespace: "monitoring".to_owned(),
        service: "thanos-query".to_owned(),
        port: 10902,
        flavour: prom::Flavour::Thanos,
    };
    let mapped = candidate(&found).expect("a valid port");
    assert_eq!(mapped.port, 10902);
    assert_eq!(mapped.flavour, PrometheusFlavour::Thanos);
    assert_eq!(mapped.service, "thanos-query");
    // A port no Service can have is left out, never squeezed into range.
    let bad = prom::PrometheusCandidate {
        port: 70_000,
        ..found
    };
    assert_eq!(candidate(&bad), None);
}

/// derived: owner report 2026-12-01 (EKS with Calico). KubeCortex AI's own 10 s limit ends a proxy check
/// before the API server's ~30 s dial error, so the timeout is the control-plane-cannot-reach
/// case as far as the review and the offer go.
#[test]
fn a_timeout_through_the_proxy_asks_the_review_and_is_no_answer() {
    let error = PrometheusError::Timeout { seconds: 10 };
    assert!(wants_port_forward_review(
        &error,
        MetricsTransport::ServiceProxy
    ));
    for access in [
        PortForwardAccess::Allowed,
        PortForwardAccess::Denied,
        PortForwardAccess::NotChecked,
    ] {
        assert_eq!(
            check_failure(&error, access, MetricsTransport::ServiceProxy),
            FailureVerdict::Source(MetricsSourceStatus::NoAnswerThroughProxy {
                seconds: 10,
                port_forward: access,
            })
        );
    }
}

/// A port-forward that times out is not the proxy's problem: it stays `Unreachable` naming the
/// timeout, and no review is asked (today's behaviour, kept).
#[test]
fn a_timeout_through_a_port_forward_stays_unreachable_other() {
    let error = PrometheusError::Timeout { seconds: 10 };
    assert!(!wants_port_forward_review(
        &error,
        MetricsTransport::PortForward
    ));
    let FailureVerdict::Source(MetricsSourceStatus::Unreachable { cause, detail }) = check_failure(
        &error,
        PortForwardAccess::NotChecked,
        MetricsTransport::PortForward,
    ) else {
        panic!("a port-forward timeout is unreachable");
    };
    assert_eq!(cause, UnreachableCause::Other);
    assert!(detail.contains("10 s"), "{detail}");
}

/// The proxy failures keep asking the review whatever the transport says about a timeout.
#[test]
fn only_the_timeout_depends_on_the_transport() {
    let forbidden = PrometheusError::Proxy(ProxyFailure::Forbidden {
        message: "no".to_owned(),
    });
    assert!(wants_port_forward_review(
        &forbidden,
        MetricsTransport::ServiceProxy
    ));
    assert!(!wants_port_forward_review(
        &PrometheusError::NotPrometheus,
        MetricsTransport::ServiceProxy
    ));
}
