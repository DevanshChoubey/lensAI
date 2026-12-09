//! Checking a metrics source and turning `kubecortex-kube` Prometheus errors into source states and
//! query errors (Wave 16 phase 1). Pure: the kube backend calls these with what it got.

use kubecortex_core::{
    ForwardedPod, MetricsSourceStatus, MetricsTransport, PortForwardAccess, PrometheusCandidate,
    PrometheusFlavour, QueryError, QueryErrorKind, Target, UnreachableCause,
};
use kubecortex_kube::prometheus::{self as prom, PrometheusError, ProxyFailure};

use super::convert::{FailureVerdict, classify_failure};

/// What checking one endpoint found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCheck {
    /// `Reachable`, or the failure state (never `NotChecked`, `Detected`, `Configured` or `Off`).
    pub status: MetricsSourceStatus,
    /// The pod a port-forward went to (and the one it replaced), for the port-forward transport.
    pub forwarded: Option<ForwardedPod>,
}

/// Whether a check that failed this way asks a `SelfSubjectAccessReview` for `pods/portforward`
/// before deciding what to offer: a forbidden proxy, a control plane that cannot reach the pod
/// (owner decisions 2026-12-01), and a timeout through the API server proxy, which is KubeCortex AI's
/// own limit running out before the API server says why (a port-forward's timeout is not the
/// proxy's problem and asks nothing).
#[must_use]
pub fn wants_port_forward_review(error: &PrometheusError, transport: MetricsTransport) -> bool {
    match error {
        PrometheusError::Proxy(
            ProxyFailure::Forbidden { .. } | ProxyFailure::ControlPlaneCannotReach { .. },
        ) => true,
        PrometheusError::Timeout { .. } => match transport {
            MetricsTransport::ServiceProxy => true,
            MetricsTransport::PortForward | MetricsTransport::External => false,
        },
        PrometheusError::Proxy(_)
        | PrometheusError::NotJson
        | PrometheusError::NotPrometheus
        | PrometheusError::Request(_)
        | PrometheusError::Transport(_)
        | PrometheusError::BodyTooLarge { .. }
        | PrometheusError::NoResult
        | PrometheusError::Query { .. }
        | PrometheusError::ResultType { .. }
        | PrometheusError::Range(_)
        | PrometheusError::ServiceListForbidden(_)
        | PrometheusError::ServiceListFailed(_)
        | PrometheusError::Forward(_) => false,
    }
}

fn unreachable(cause: UnreachableCause, detail: String) -> FailureVerdict {
    FailureVerdict::Source(MetricsSourceStatus::Unreachable { cause, detail })
}

/// The state a failed check is in. A proxy failure goes through [`classify_failure`]; an answer
/// that is not Prometheus's (not JSON, or JSON without the envelope) means the Service or port is
/// wrong; a timeout through the API server proxy is `NoAnswerThroughProxy` (the proxy's own dial
/// error would come later than KubeCortex AI's limit); everything else is `Unreachable` naming the error.
#[must_use]
pub fn check_failure(
    error: &PrometheusError,
    port_forward: PortForwardAccess,
    transport: MetricsTransport,
) -> FailureVerdict {
    match error {
        PrometheusError::Proxy(failure) => classify_failure(failure, port_forward),
        PrometheusError::Timeout { seconds } => match transport {
            MetricsTransport::ServiceProxy => {
                FailureVerdict::Source(MetricsSourceStatus::NoAnswerThroughProxy {
                    seconds: *seconds,
                    port_forward,
                })
            }
            MetricsTransport::PortForward | MetricsTransport::External => {
                unreachable(UnreachableCause::Other, error.to_string())
            }
        },
        PrometheusError::NotJson | PrometheusError::NotPrometheus => unreachable(
            UnreachableCause::NotPrometheus,
            format!("something answers on that port, but not the Prometheus API ({error})"),
        ),
        PrometheusError::Request(_)
        | PrometheusError::Transport(_)
        | PrometheusError::BodyTooLarge { .. }
        | PrometheusError::NoResult
        | PrometheusError::Query { .. }
        | PrometheusError::ResultType { .. }
        | PrometheusError::Range(_)
        | PrometheusError::ServiceListForbidden(_)
        | PrometheusError::ServiceListFailed(_)
        | PrometheusError::Forward(_) => unreachable(UnreachableCause::Other, error.to_string()),
    }
}

/// The query error for a failed range or probe query: a forbidden proxy is `Forbidden`, refused
/// credentials are `AuthExpired`, the rest `Other`, each naming the error.
#[must_use]
pub fn query_failure(error: &PrometheusError, target: Target) -> QueryError {
    let kind = match error {
        PrometheusError::Proxy(ProxyFailure::Forbidden { .. })
        | PrometheusError::ServiceListForbidden(_) => QueryErrorKind::Forbidden,
        PrometheusError::Proxy(ProxyFailure::ApiServerUnauthorized { .. }) => {
            QueryErrorKind::AuthExpired
        }
        PrometheusError::Transport(_) => QueryErrorKind::ConnectionFailed,
        PrometheusError::Proxy(
            ProxyFailure::BackendAuthRefused { .. }
            | ProxyFailure::ControlPlaneCannotReach { .. }
            | ProxyFailure::NoEndpoints { .. }
            | ProxyFailure::ServiceNotFound { .. }
            | ProxyFailure::Unexpected { .. },
        )
        | PrometheusError::Request(_)
        | PrometheusError::Timeout { .. }
        | PrometheusError::BodyTooLarge { .. }
        | PrometheusError::NotJson
        | PrometheusError::NotPrometheus
        | PrometheusError::NoResult
        | PrometheusError::Query { .. }
        | PrometheusError::ResultType { .. }
        | PrometheusError::Range(_)
        | PrometheusError::ServiceListFailed(_)
        | PrometheusError::Forward(_) => QueryErrorKind::Other,
    };
    QueryError {
        kind,
        target,
        message: error.to_string(),
    }
}

/// A discovered Service in KubeCortex AI's terms. A port outside 1..=65535 cannot come from a valid
/// Service; such a candidate is left out rather than given a made-up port.
#[must_use]
pub(crate) fn candidate(found: &prom::PrometheusCandidate) -> Option<PrometheusCandidate> {
    let port = u16::try_from(found.port).ok()?;
    let flavour = match found.flavour {
        prom::Flavour::Prometheus => PrometheusFlavour::Prometheus,
        prom::Flavour::Thanos => PrometheusFlavour::Thanos,
        prom::Flavour::Mimir => PrometheusFlavour::Mimir,
        prom::Flavour::VictoriaMetrics => PrometheusFlavour::VictoriaMetrics,
    };
    Some(PrometheusCandidate {
        namespace: found.namespace.clone(),
        service: found.service.clone(),
        port,
        flavour,
    })
}
