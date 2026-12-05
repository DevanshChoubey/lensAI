//! Honest kinds for the failures of Wave 5's writes and streams (rules A1, A5, D7).
//!
//! `kube_error::kind_for_status` knows only 401 and 403, and other modules pin that. Replace,
//! create, exec and port-forward need more: a 409 `Conflict` is the resource-version
//! precondition failing, and a WebSocket upgrade that the server refuses reports only an HTTP
//! status. Nothing here guesses: a status it cannot place is [`QueryErrorKind::Other`].

use super::kube_error::{CallError, kind_for_status};
use kubecortex_core::{QueryError, QueryErrorKind, Target};
use kubecortex_kube::kube;
use kubecortex_kube::kube::client::UpgradeConnectionError;

/// The text of the API server's 404 for a path it does not route at all (an API group or
/// resource it does not serve), as opposed to a 404 for a missing object, which names the
/// object (`pods "x" not found`).
const NOT_ROUTED: &str = "the server could not find the requested resource";

/// The kind of a failure the API server reported with `code`, `reason` and `message`.
///
/// - 401 and 403: as [`kind_for_status`].
/// - 409 with reason `Conflict`: [`QueryErrorKind::Conflict`], the resource-version
///   precondition. A 409 for any other reason (`AlreadyExists`) is `Other`: the object moved
///   under nobody.
/// - 404 whose message is the unrouted-path text: [`QueryErrorKind::NotServed`]. Any other 404
///   is a missing object and is `Other`, with the server's words.
pub(super) fn kind_for_failure(code: u16, reason: &str, message: &str) -> QueryErrorKind {
    match code {
        409 if reason == "Conflict" => QueryErrorKind::Conflict,
        404 if message == NOT_ROUTED => QueryErrorKind::NotServed,
        _ => kind_for_status(code),
    }
}

/// A [`CallError`] as the app shows it, aimed at `target`, with the kinds above and with a
/// refused WebSocket upgrade (exec, port-forward) read from its HTTP status.
pub(super) fn describe(error: &CallError, target: &Target) -> QueryError {
    match error {
        CallError::Kube(kube::Error::Api(status)) => QueryError {
            kind: kind_for_failure(status.code, &status.reason, &status.message),
            target: target.clone(),
            message: if status.message.is_empty() {
                error.to_query_error(target).message
            } else {
                status.message.clone()
            },
        },
        CallError::Kube(kube::Error::UpgradeConnection(
            UpgradeConnectionError::ProtocolSwitch(code),
        )) => QueryError {
            kind: kind_for_status(code.as_u16()),
            target: target.clone(),
            message: format!(
                "the API server refused to open the connection (HTTP {})",
                code.as_u16()
            ),
        },
        CallError::Kube(_) | CallError::TimedOut => error.to_query_error(target),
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
            kind: "Deployment".to_owned(),
            name: Some("api".to_owned()),
        }
    }

    fn api_error(code: u16, reason: &str, message: &str) -> CallError {
        CallError::Kube(kube::Error::Api(Box::new(
            Status::failure(message, reason).with_code(code),
        )))
    }

    #[test]
    fn a_conflict_is_only_a_409_with_reason_conflict() {
        // provenance: derived from kube-core 4.2.1 `response.rs` (`StatusReasons`: CONFLICT
        // "Conflict" and ALREADY_EXISTS "AlreadyExists" are both documented "Status code 409"),
        // and the Kubernetes API concepts page on resource versions
        // (https://kubernetes.io/docs/reference/using-api/api-concepts/#resource-versions: an
        // update with a stale `resourceVersion` fails with 409 Conflict). Not observed against a
        // cluster: pending a live check.
        assert_eq!(
            kind_for_failure(409, "Conflict", "the object has been modified"),
            QueryErrorKind::Conflict
        );
        assert_eq!(
            kind_for_failure(409, "AlreadyExists", "pods \"x\" already exists"),
            QueryErrorKind::Other
        );
    }

    #[test]
    fn only_the_unrouted_404_means_not_served() {
        // provenance: derived from upstream (rev e46211d0) `manifest.rs` (doc comment near line
        // 1030 and a test response at line 2736: a server answering a path it does not route
        // sends `404` with the message "the server could not find the requested resource") and
        // `watch.rs:1023`, which recognises the same text. A 404 for a missing object names the
        // object instead (`deployments.apps "api" not found`). Not observed against a cluster
        // by this task: pending.
        assert_eq!(
            kind_for_failure(404, "NotFound", NOT_ROUTED),
            QueryErrorKind::NotServed
        );
        assert_eq!(
            kind_for_failure(404, "NotFound", "deployments.apps \"api\" not found"),
            QueryErrorKind::Other
        );
    }

    #[test]
    fn auth_and_rbac_keep_their_kinds_and_the_rest_is_other() {
        // provenance: derived from the same HTTP status table as `kind_for_status`.
        assert_eq!(kind_for_failure(401, "", ""), QueryErrorKind::AuthExpired);
        assert_eq!(
            kind_for_failure(403, "Forbidden", ""),
            QueryErrorKind::Forbidden
        );
        for code in [400, 422, 429, 500, 503] {
            assert_eq!(
                kind_for_failure(code, "", ""),
                QueryErrorKind::Other,
                "{code}"
            );
        }
    }

    #[test]
    fn a_status_keeps_the_servers_words_and_a_refused_upgrade_its_http_code() {
        // provenance: derived from rule A1 (the server's message verbatim) and kube-client
        // 4.2.1 `client/upgrade.rs` `UpgradeConnectionError::ProtocolSwitch`, which carries only
        // the HTTP status of a refused WebSocket upgrade. That RBAC denial of `pods/exec` or
        // `pods/portforward` arrives as 403 is pending a live check.
        let shown = describe(
            &api_error(
                409,
                "Conflict",
                "the object has been modified; please retry",
            ),
            &target(),
        );
        assert_eq!(shown.kind, QueryErrorKind::Conflict);
        assert_eq!(shown.message, "the object has been modified; please retry");
        let refused = CallError::Kube(kube::Error::UpgradeConnection(
            UpgradeConnectionError::ProtocolSwitch("403".parse().expect("a status code")),
        ));
        let shown = describe(&refused, &target());
        assert_eq!(shown.kind, QueryErrorKind::Forbidden);
        assert!(shown.message.contains("HTTP 403"), "{}", shown.message);
    }

    #[test]
    fn a_timeout_is_a_connection_failure() {
        // provenance: derived from `CallError::to_query_error`: no answer within the budget.
        let shown = describe(&CallError::TimedOut, &target());
        assert_eq!(shown.kind, QueryErrorKind::ConnectionFailed);
    }
}
