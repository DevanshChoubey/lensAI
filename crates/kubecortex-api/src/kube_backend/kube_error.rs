//! Turning kube-rs failures into [`QueryError`]s and bounding one-shot calls (rules A1, D7).

use super::classify::query_error;
use kubecortex_core::{QueryError, QueryErrorKind, Target};
use kubecortex_kube::connect::request_timeout;
use kubecortex_kube::kube;
use std::future::Future;

/// How a one-shot kube-rs call failed.
#[derive(Debug)]
pub(super) enum CallError {
    /// The client or the server answered with an error.
    Kube(kube::Error),
    /// No answer arrived within KubeCortex's request budget. The server may still have acted.
    TimedOut,
}

impl CallError {
    /// The HTTP status code of an API server `Status`, when the server answered with one.
    pub(super) fn status_code(&self) -> Option<u16> {
        match self {
            Self::Kube(kube::Error::Api(status)) => Some(status.code),
            Self::Kube(_) | Self::TimedOut => None,
        }
    }

    /// Whether the server answered at all. A timeout or a transport error leaves it unknown
    /// whether a request that changes state took effect.
    pub(super) fn server_answered(&self) -> bool {
        self.status_code().is_some()
    }

    /// The error as the app shows it, aimed at `target`.
    pub(super) fn to_query_error(&self, target: &Target) -> QueryError {
        match self {
            Self::Kube(kube::Error::Api(status)) => QueryError {
                kind: kind_for_status(status.code),
                target: target.clone(),
                message: status_message(&status.message, &status.reason, status.code),
            },
            // `kube::Error::Api` prints a Debug dump of the whole `Status`, so only the other
            // variants go through their `Display` text.
            Self::Kube(other) => query_error(target, &other.to_string()),
            Self::TimedOut => QueryError {
                kind: QueryErrorKind::ConnectionFailed,
                target: target.clone(),
                message: "the API server did not answer in time".to_owned(),
            },
        }
    }
}

/// The failure kind an HTTP status code means (Kubernetes API conventions): 401 is a missing or
/// expired credential, 403 is RBAC. Any other code is [`QueryErrorKind::Other`], never guessed.
pub(super) fn kind_for_status(code: u16) -> QueryErrorKind {
    match code {
        401 => QueryErrorKind::AuthExpired,
        403 => QueryErrorKind::Forbidden,
        _ => QueryErrorKind::Other,
    }
}

fn status_message(message: &str, reason: &str, code: u16) -> String {
    if !message.is_empty() {
        message.to_owned()
    } else if !reason.is_empty() {
        reason.to_owned()
    } else {
        format!("the API server answered HTTP {code}")
    }
}

/// Runs a one-shot kube-rs call within KubeCortex's request timeout.
pub(super) async fn call<T>(
    request: impl Future<Output = Result<T, kube::Error>>,
) -> Result<T, CallError> {
    match tokio::time::timeout(request_timeout(), request).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(CallError::Kube(error)),
        Err(_elapsed) => Err(CallError::TimedOut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;
    use kubecortex_kube::kube::core::Status;

    fn target() -> Target {
        Target {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: "Pod".to_owned(),
            name: Some("api-1".to_owned()),
        }
    }

    fn api_error(code: u16, message: &str, reason: &str) -> CallError {
        CallError::Kube(kube::Error::Api(Box::new(
            Status::failure(message, reason).with_code(code),
        )))
    }

    #[test]
    fn http_codes_map_to_kinds() {
        // provenance: derived from the Kubernetes API conventions (HTTP status codes: 401
        // Unauthorized, 403 Forbidden, 404 Not Found, 409 Conflict;
        // https://kubernetes.io/docs/reference/using-api/api-concepts/#http-status-codes),
        // read 2026-11-29. Only 401 and 403 have a kind of their own; the rest is `Other`.
        assert_eq!(kind_for_status(401), QueryErrorKind::AuthExpired);
        assert_eq!(kind_for_status(403), QueryErrorKind::Forbidden);
        for code in [400, 404, 409, 422, 429, 500, 503] {
            assert_eq!(kind_for_status(code), QueryErrorKind::Other, "{code}");
        }
    }

    #[test]
    fn a_status_shows_its_message_not_its_debug_dump() {
        // provenance: derived from the meta/v1 Status type (message is the human-readable text);
        // the fixture message is fictional.
        let error = api_error(
            403,
            "pods \"api-1\" is forbidden: User \"dana\" cannot delete",
            "Forbidden",
        );
        let shown = error.to_query_error(&target());
        assert_eq!(shown.kind, QueryErrorKind::Forbidden);
        assert_eq!(
            shown.message,
            "pods \"api-1\" is forbidden: User \"dana\" cannot delete"
        );
        assert_eq!(shown.target, target());
    }

    #[test]
    fn a_status_without_text_still_says_something() {
        // provenance: derived from rule A1/B3: an error with no text still names what happened.
        let shown = api_error(500, "", "InternalError").to_query_error(&target());
        assert_eq!(shown.message, "InternalError");
        let shown = api_error(502, "", "").to_query_error(&target());
        assert_eq!(shown.message, "the API server answered HTTP 502");
    }

    #[test]
    fn only_a_status_means_the_server_answered() {
        // provenance: derived from rule A5: a timeout leaves the outcome of a write unknown.
        assert!(api_error(409, "x", "Conflict").server_answered());
        assert_eq!(api_error(409, "x", "Conflict").status_code(), Some(409));
        assert!(!CallError::TimedOut.server_answered());
        let timed_out = CallError::TimedOut.to_query_error(&target());
        assert_eq!(timed_out.kind, QueryErrorKind::ConnectionFailed);
    }
}
