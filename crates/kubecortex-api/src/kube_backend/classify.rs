//! Sorting KubeCortex and kube-rs error text into [`QueryErrorKind`], with secrets removed
//! (rules A1, D7).

use kubecortex_core::{QueryError, QueryErrorKind, Target};

/// Marker prefix KubeCortex puts on an error that needs an interactive sign-in
/// (`NEEDS_CLUSTER_LOGIN` in `auth_resolver.rs`, rev e46211d0).
const NEEDS_LOGIN_MARKER: &str = "NEEDS_CLUSTER_LOGIN";

/// Auth error texts that carry a credential or plugin output after their label, so only the
/// label is kept (rule D7). Each is a `thiserror` format string of `kube-client` 4.2.1,
/// `client/auth/mod.rs`.
const AUTH_LABELS_WITH_PAYLOAD: [&str; 7] = [
    "invalid basic auth",
    "invalid bearer token",
    "failed to parse auth exec output",
    "failed exec auth",
    "failed OAuth",
    "failed OIDC",
    "failed to parse token-key",
];

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Sorts a KubeCortex or kube-rs error string into a [`QueryErrorKind`] and the text safe to show.
///
/// Message shapes (derived): kubecortex `connect.rs` (rev e46211d0) for kubeconfig and client
/// construction errors, `watch.rs` `is_permanent_watch_error` for the only error a running
/// watch returns (text containing "forbidden", case-insensitively), `kube-client` 4.2.1
/// `error.rs` and `client/auth/mod.rs` for the `Display` of connection and auth errors, and
/// `kube-core` `Status` (`code: 401` in its `Debug` part, as `kube::Error::Api` prints it).
/// Anything not recognised is [`QueryErrorKind::Other`], never guessed.
pub(super) fn classify_watch_error(message: &str) -> (QueryErrorKind, String) {
    let lower = message.to_ascii_lowercase();
    if lower.contains("forbidden") {
        return (QueryErrorKind::Forbidden, message.to_owned());
    }
    // A list or watch of a group or resource the API server does not route: the CRD is not
    // installed. Not a read failure (Wave 30).
    if contains_any(
        &lower,
        &[
            "404 page not found",
            "the server could not find the requested resource",
        ],
    ) {
        return (QueryErrorKind::NotServed, message.to_owned());
    }
    if message.starts_with(NEEDS_LOGIN_MARKER)
        || contains_any(
            &lower,
            &[
                "unauthorized",
                "code: 401",
                "unable to run auth exec",
                "auth exec command",
                "exec plugin",
                "failed exec auth",
                "failed oauth",
                "failed oidc",
                "invalid bearer token",
                "invalid basic auth",
                "failed to parse auth exec output",
                "failed to read token file",
                "auth error",
            ],
        )
    {
        return (QueryErrorKind::AuthExpired, redact_auth(message));
    }
    if contains_any(
        &lower,
        &[
            "not found in kubeconfig",
            "has no cluster/user",
            "is missing its cluster or user",
            "kubeconfig contains no contexts",
            "context not found",
            "pinned context",
            "pinned kubeconfig",
            "failed to infer config",
            "failed to load current context",
            "failed to determine current context",
            "failed to load the cluster of context",
            "failed to find the path of kubeconfig",
            "failed to read kubeconfig",
            "failed to parse kubeconfig yaml",
            "cluster url is missing",
            "failed to parse cluster url",
            "failed to load certificate authority",
            "failed to load client certificate",
            "failed to load client key",
            "failed to infer provided configuration",
        ],
    ) {
        return (QueryErrorKind::BadKubeconfig, redact_kubeconfig(message));
    }
    if contains_any(
        &lower,
        &[
            "connection timed out",
            "timed out",
            "connection refused",
            "connection reset",
            "error trying to connect",
            "dns error",
            "hyperror",
            "serviceerror",
            "tls error",
            "network is unreachable",
        ],
    ) {
        return (QueryErrorKind::ConnectionFailed, message.to_owned());
    }
    (QueryErrorKind::Other, message.to_owned())
}

/// Cuts an auth error down to what names the failure, dropping anything after a payload label
/// or a quoted plugin output (rule D7: exec-credential output never reaches the UI or logs).
fn redact_auth(message: &str) -> String {
    for label in AUTH_LABELS_WITH_PAYLOAD {
        if let Some(at) = message.find(label) {
            return message
                .get(at..at + label.len())
                .unwrap_or(label)
                .to_owned();
        }
    }
    // `auth exec command '{cmd}' failed with status {status}: {out:?}`: the output is a quoted
    // Debug string after `: "`.
    match message.find(": \"") {
        Some(at) => message.get(..at).unwrap_or(message).to_owned(),
        None => message.to_owned(),
    }
}

/// A kubeconfig parse error can quote the file's text (rule D7), so only its label is kept.
fn redact_kubeconfig(message: &str) -> String {
    const LABEL: &str = "failed to parse kubeconfig YAML";
    match message.find(LABEL) {
        Some(at) => message
            .get(at..at + LABEL.len())
            .unwrap_or(LABEL)
            .to_owned(),
        None => message.to_owned(),
    }
}

pub(super) fn query_error(target: &Target, message: &str) -> QueryError {
    let (kind, message) = classify_watch_error(message);
    QueryError {
        kind,
        target: target.clone(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            context: kubecortex_core::ContextId("ctx-a".to_owned()),
            namespace: None,
            kind: "Pod".to_owned(),
            name: None,
        }
    }

    fn kind_of(message: &str) -> QueryErrorKind {
        classify_watch_error(message).0
    }

    #[test]
    fn an_unrouted_list_is_not_served() {
        // provenance: observed 2026-12-07, the owner's build on a cluster with Argo CD and no
        // Flux: the Flux Kustomization and HelmRelease watches failed with "404 page not found"
        // (the API server's body for a path it does not route). The second text is the
        // `Status` message for an unrouted resource, as `write_error.rs` `NOT_ROUTED` already
        // reads it for writes.
        assert_eq!(
            kind_of("ApiError: 404 page not found"),
            QueryErrorKind::NotServed
        );
        assert_eq!(
            kind_of("the server could not find the requested resource"),
            QueryErrorKind::NotServed
        );
        assert_eq!(kind_of("pods \"x\" not found"), QueryErrorKind::Other);
    }

    #[test]
    fn forbidden_is_found_in_any_case() {
        // provenance: derived from upstream is_permanent_watch_error (watch.rs:117), which tests
        // `to_ascii_lowercase().contains("forbidden")`; the API server's text is
        // `pods is forbidden: User "u" cannot list resource "pods" ...` (fictional user).
        assert_eq!(
            kind_of("ApiError: pods is forbidden: User \"dana\" cannot list resource \"pods\""),
            QueryErrorKind::Forbidden
        );
        assert_eq!(kind_of("Forbidden"), QueryErrorKind::Forbidden);
    }

    #[test]
    fn sign_in_failures_are_auth_expired() {
        // provenance: derived from kube-client 4.2.1 client/auth/mod.rs error strings and kubecortex
        // auth_resolver.rs NEEDS_CLUSTER_LOGIN marker; kube-core Status Debug prints `code: 401`.
        for m in [
            "NEEDS_CLUSTER_LOGIN:key-1:ctx-a",
            "ApiError: Unauthorized: Unauthorized (Status { code: 401, .. })",
            "auth error: unable to run auth exec: No such file or directory",
            "exec plugin 'cloud-login' was not found on KubeCortex's PATH (/usr/bin): x",
            "failed OIDC: refresh token expired",
        ] {
            assert_eq!(kind_of(m), QueryErrorKind::AuthExpired, "{m}");
        }
    }

    #[test]
    fn a_bare_number_is_not_a_sign_in_failure() {
        // provenance: derived from the KubeCortex comment on is_permanent_watch_error: a bare
        // "401" substring risks false positives such as a byte count.
        assert_eq!(kind_of("read 14013 bytes"), QueryErrorKind::Other);
    }

    #[test]
    fn plugin_output_and_tokens_are_not_shown() {
        // provenance: derived from rule D7 and kube-client's `auth exec command '{cmd}' failed
        // with status {status}: {out:?}` and `invalid bearer token: {0}` formats.
        let (_, shown) = classify_watch_error(
            "auth exec command 'cloud-login' failed with status exit status: 1: \"secret-token-text\"",
        );
        assert!(!shown.contains("secret-token-text"), "{shown}");
        assert!(shown.contains("cloud-login"));
        let (kind, shown) = classify_watch_error("invalid bearer token: abc123-secret");
        assert_eq!(kind, QueryErrorKind::AuthExpired);
        assert!(!shown.contains("abc123"), "{shown}");
    }

    #[test]
    fn kubeconfig_problems_are_bad_kubeconfig() {
        // provenance: derived from upstream connect.rs (rev e46211d0) format strings.
        for m in [
            "context 'ctx-a' not found in kubeconfig",
            "context 'ctx-a' has no cluster/user",
            "context 'ctx-a' is missing its cluster or user here",
            "Pinned context is unavailable or ambiguous",
            "Failed to infer configuration: x",
            // kube-client 4.2.1 config/mod.rs error strings; the first is what an unknown
            // context name produced when run against the pinned kubecortex.
            "failed to load current context: no-such",
            "failed to load the cluster of context: ctx-a",
            "failed to parse cluster url: bad",
        ] {
            assert_eq!(kind_of(m), QueryErrorKind::BadKubeconfig, "{m}");
        }
    }

    #[test]
    fn a_yaml_parse_error_does_not_quote_the_file() {
        // provenance: derived from rule D7 and kube-client's `failed to parse kubeconfig YAML:
        // {0}`, whose serde error can quote input text.
        let (kind, shown) =
            classify_watch_error("failed to parse kubeconfig YAML: token: hunter2-fictional");
        assert_eq!(kind, QueryErrorKind::BadKubeconfig);
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn unreachable_servers_are_connection_failed() {
        // provenance: derived from upstream connect.rs ("connection timed out") and kube-client
        // error.rs (`HyperError: {0}`, `ServiceError: {0}`).
        for m in [
            "connection timed out",
            "HyperError: error trying to connect: tcp connect error: Connection refused",
            "ServiceError: buffer full",
        ] {
            assert_eq!(kind_of(m), QueryErrorKind::ConnectionFailed, "{m}");
        }
    }

    #[test]
    fn unrecognised_text_is_other_and_kept() {
        // provenance: derived from rule A1: never guess a kind.
        assert_eq!(
            classify_watch_error("something odd"),
            (QueryErrorKind::Other, "something odd".to_owned())
        );
    }

    #[test]
    fn the_error_names_context_namespace_and_kind() {
        // provenance: derived from rule B3 and kubecortex_core::Target.
        let t = Target {
            namespace: Some("shop".to_owned()),
            ..target()
        };
        let err = query_error(&t, "pods is forbidden: nope");
        assert_eq!(err.target, t);
        assert_eq!(err.kind, QueryErrorKind::Forbidden);
    }
}
