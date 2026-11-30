//! Checking a metrics source and turning `lensai-kube` Prometheus errors into source states and
//! query errors (Wave 16 phase 1). Pure: the kube backend calls these with what it got.

use lensai_core::{
    ForwardedPod, MetricsSourceStatus, PortForwardAccess, PrometheusCandidate, PrometheusFlavour,
    QueryError, QueryErrorKind, Target, UnreachableCause,
};
use lensai_kube::prometheus::{self as prom, PrometheusError, ProxyFailure};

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
/// before deciding what to offer: only a forbidden proxy and a control plane that cannot reach
/// the pod (owner decisions 2026-12-01).
#[must_use]
pub fn wants_port_forward_review(error: &PrometheusError) -> bool {
    matches!(
        error,
        PrometheusError::Proxy(
            ProxyFailure::Forbidden { .. } | ProxyFailure::ControlPlaneCannotReach { .. }
        )
    )
}

fn unreachable(cause: UnreachableCause, detail: String) -> FailureVerdict {
    FailureVerdict::Source(MetricsSourceStatus::Unreachable { cause, detail })
}

/// The state a failed check is in. A proxy failure goes through [`classify_failure`]; an answer
/// that is not Prometheus's (not JSON, or JSON without the envelope) means the Service or port is
/// wrong; everything else is `Unreachable` naming the error.
#[must_use]
pub fn check_failure(error: &PrometheusError, port_forward: PortForwardAccess) -> FailureVerdict {
    match error {
        PrometheusError::Proxy(failure) => classify_failure(failure, port_forward),
        PrometheusError::NotJson | PrometheusError::NotPrometheus => unreachable(
            UnreachableCause::NotPrometheus,
            format!("something answers on that port, but not the Prometheus API ({error})"),
        ),
        PrometheusError::Request(_)
        | PrometheusError::Timeout { .. }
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

/// A discovered Service in lensAI's terms. A port outside 1..=65535 cannot come from a valid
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
