//! [`ClusterBackend`] over srelens's `srelens-kube` crate (rules C2, C3, G1).
//!
//! Creating the backend contacts no cluster (rule D6): [`ClientCache`] builds a client the first
//! time a watch asks for one. Dropping a watch future drops the srelens watch with it, which
//! closes its connection (rule D4).
//!
//! Reporting rules (A1, A2):
//! - Every srelens update is a full list, reported as [`ResultScope::Complete`].
//! - `WatchStatus::Reconnecting` becomes [`WatchSink::dropped`]. `Live` needs no call: the next
//!   update is reported through [`WatchSink::rows`], which marks the result live again.
//! - If a summary cannot be turned into a row exactly (an unreadable ready count, a negative
//!   restart count, a creation time that is not RFC 3339), the whole update is reported as a
//!   [`QueryErrorKind::Other`] failure naming the object. A row with a guessed value would be a
//!   wrong number on screen, and one missing row would pass for a pod that does not exist. The
//!   next good update replaces the failure.
//! - A watch that ends, with or without an error, never leaves the last value showing as live.

use crate::actions::target_of;
use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::logs::{LogRequest, LogSink};
use jiff::Timestamp;
use lens_core::{
    Action, ActionOutcome, ContextId, ContextInfo, DryRun, EventRow, NamespacePhase, NamespaceRow,
    NamespaceScope, ObjectRef, PodDetail, PodPhase, PodRow, QueryError, QueryErrorKind,
    QueryResult, ReadyCount, ResultScope, StreamState, Target,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::context_resolve::{SourceConfig, resolve_from};
use srelens_kube::kube::config::Kubeconfig;
use srelens_kube::watch::{
    NamespaceSummary, WatchStatus, watch_namespaces as srelens_watch_namespaces,
    watch_pods as srelens_watch_pods,
};
use srelens_kube::workloads::PodSummary;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The srelens-backed [`ClusterBackend`].
pub struct SrelensBackend {
    paths: Vec<PathBuf>,
    cache: Arc<ClientCache>,
}

impl SrelensBackend {
    /// Creates a backend over the kubeconfig files `paths`. Reads nothing and contacts no cluster
    /// (rule D6).
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let cache = ClientCache::new_many(paths.clone());
        Self { paths, cache }
    }
}

impl ClusterBackend for SrelensBackend {
    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        // Integrator note: srelens's own resolver is used here so the ids listed are exactly the
        // names `ClientCache::get` accepts, including the file prefix it adds to a name that two
        // files share. `lens-api`'s kubeconfig reader may replace this later.
        let mut looked_in = Vec::new();
        let mut configs = Vec::new();
        for path in &self.paths {
            if !path.try_exists().unwrap_or(false) {
                looked_in.push(path.clone());
                continue;
            }
            // A parse error can quote credential values, so it is never passed on (rule D7).
            let config = Kubeconfig::read_from(path).map_err(|_| BackendError::Kubeconfig {
                path: path.clone(),
                message: "the file could not be read or is not a valid kubeconfig".to_owned(),
            })?;
            configs.push(SourceConfig {
                source: path.clone(),
                config,
            });
        }
        if configs.is_empty() {
            return Err(BackendError::NoKubeconfig { looked_in });
        }
        let mut contexts: Vec<ContextInfo> = resolve_from(&configs)
            .into_iter()
            .map(|c| ContextInfo {
                id: ContextId(c.display_name),
                cluster: c.cluster,
                server: c.server,
                user: c.user,
                namespace: Some(c.namespace).filter(|ns| !ns.is_empty()),
                source: c.source,
                is_current: c.is_current,
            })
            .collect();
        contexts.sort();
        Ok(contexts)
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        let cache = Arc::clone(&self.cache);
        let target = Target {
            context: context.clone(),
            namespace: None,
            kind: "Namespace".to_owned(),
            name: None,
        };
        Box::pin(async move {
            let update_sink = sink.clone();
            let update_target = target.clone();
            let status_sink = sink.clone();
            let outcome = srelens_watch_namespaces(
                cache,
                context.0,
                String::new(),
                move |summaries: Vec<NamespaceSummary>| match namespace_rows(&summaries) {
                    Ok(rows) => update_sink.rows(rows, ResultScope::Complete),
                    Err(e) => update_sink.failed(row_failure(&update_target, &e)),
                },
                move |status| report_status(status, &status_sink),
            )
            .await;
            finish(outcome, &target, &sink);
        })
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        let cache = Arc::clone(&self.cache);
        let (namespace, target_namespace) = match scope {
            NamespaceScope::All => (String::new(), None),
            NamespaceScope::One(ns) => (ns.clone(), Some(ns)),
        };
        let target = Target {
            context: context.clone(),
            namespace: target_namespace,
            kind: "Pod".to_owned(),
            name: None,
        };
        Box::pin(async move {
            let update_sink = sink.clone();
            let update_target = target.clone();
            let status_sink = sink.clone();
            let outcome = srelens_watch_pods(
                cache,
                context.0,
                namespace,
                move |summaries: Vec<PodSummary>| match pod_rows(&summaries) {
                    Ok(rows) => update_sink.rows(rows, ResultScope::Complete),
                    Err(e) => update_sink.failed(row_failure(&update_target, &e)),
                },
                move |status| report_status(status, &status_sink),
            )
            .await;
            finish(outcome, &target, &sink);
        })
    }

    // Wave 2 step 0: the actions and reads below are not wired to srelens yet (Task G). Each
    // answers honestly that it is unsupported or failed, never with a made-up value (rule A1).
    // The action methods fail rather than return a placeholder resource version, because a
    // confirmation bound to a made-up version would be a lie (rule A5).

    fn prepare(
        &self,
        _action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        let error = not_wired_error(target);
        Box::pin(async move { Err(error) })
    }

    fn execute(
        &self,
        _action: &Action,
        target: &ObjectRef,
        _resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        let error = not_wired_error(target);
        Box::pin(async move { ActionOutcome::Failed(error) })
    }

    fn get_pod(
        &self,
        _context: &ContextId,
        _namespace: &str,
        _name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        Box::pin(async {
            QueryResult::Unsupported {
                reason: NOT_WIRED_READ.to_owned(),
            }
        })
    }

    fn get_yaml(&self, _target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        Box::pin(async {
            QueryResult::Unsupported {
                reason: NOT_WIRED_READ.to_owned(),
            }
        })
    }

    fn watch_events(
        &self,
        _context: ContextId,
        _scope: NamespaceScope,
        _involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        Box::pin(async move {
            sink.unsupported(NOT_WIRED_READ);
        })
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        let target = Target {
            context: request.context,
            namespace: Some(request.namespace),
            kind: "Pod".to_owned(),
            name: Some(request.pod),
        };
        Box::pin(async move {
            sink.state(StreamState::Failed(QueryError {
                kind: QueryErrorKind::Other,
                target,
                message: NOT_WIRED_READ.to_owned(),
            }));
        })
    }
}

const NOT_WIRED_READ: &str = "this read is not wired to srelens in this build yet";

fn not_wired_error(target: &ObjectRef) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: "actions are not wired to srelens in this build yet".to_owned(),
    }
}

/// Maps srelens's connection state to the sink (rule A2). `Live` is not reported: the next
/// update marks the result live.
fn report_status<T: Clone>(status: WatchStatus, sink: &WatchSink<T>) {
    match status {
        WatchStatus::Reconnecting => sink.dropped(),
        WatchStatus::Live => {}
    }
}

/// Reports how a watch ended. Either way the last value stops showing as live (rule A2).
fn finish<T: Clone>(outcome: Result<(), String>, target: &Target, sink: &WatchSink<T>) {
    match outcome {
        Ok(()) => sink.dropped(),
        Err(message) => sink.failed(query_error(target, &message)),
    }
}

/// A row that could not be built exactly from a srelens summary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} {name}: {problem}")]
struct RowError {
    kind: &'static str,
    name: String,
    problem: String,
}

fn row_failure(target: &Target, error: &RowError) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: format!("a {error}; the list is not shown rather than shown wrong"),
    }
}

/// Parses srelens's `ready` text, always `"{ready}/{total}"` (srelens `summarise_pod`,
/// `format!("{ready_count}/{total}")` at rev e46211d0). `None` for any other shape, and for more
/// ready containers than containers.
fn parse_ready(text: &str) -> Option<ReadyCount> {
    let (ready, total) = text.split_once('/')?;
    let ready: u32 = ready.parse().ok()?;
    let total: u32 = total.parse().ok()?;
    (ready <= total).then_some(ReadyCount { ready, total })
}

/// Parses an RFC 3339 timestamp (what `k8s-openapi` serialises `metadata.creationTimestamp` as)
/// into a [`SystemTime`] with integer arithmetic only.
fn parse_time(text: &str) -> Option<SystemTime> {
    let ts: Timestamp = text.parse().ok()?;
    // A time before 1970 is refused: no object was created then, so it is a wrong value.
    let secs = u64::try_from(ts.as_second()).ok()?;
    let nanos = u32::try_from(ts.subsec_nanosecond()).ok()?;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

/// srelens counts `total` from `status.containerStatuses`, which is empty until the kubelet
/// reports, so a new pod reads `0/0` where `kubectl get pods` reads `0/N` (kubectl divides by
/// `len(spec.containers)`). The summary's `containers` lists the spec's app containers, so the
/// total comes from there when it is present. `None` when `ready` then exceeds the total.
fn with_spec_total(
    parsed: ReadyCount,
    containers: &[srelens_kube::workloads::PodContainer],
) -> Option<ReadyCount> {
    if containers.is_empty() {
        return Some(parsed);
    }
    let apps = containers.iter().filter(|c| c.kind == "app").count();
    let total = u32::try_from(apps).ok()?;
    (parsed.ready <= total).then_some(ReadyCount {
        ready: parsed.ready,
        total,
    })
}

fn pod_phase(text: &str) -> PodPhase {
    match text {
        "Pending" => PodPhase::Pending,
        "Running" => PodPhase::Running,
        "Succeeded" => PodPhase::Succeeded,
        "Failed" => PodPhase::Failed,
        "Unknown" => PodPhase::Unknown,
        other => PodPhase::Other(other.to_owned()),
    }
}

fn namespace_phase(text: &str) -> NamespacePhase {
    match text {
        "Active" => NamespacePhase::Active,
        "Terminating" => NamespacePhase::Terminating,
        other => NamespacePhase::Other(other.to_owned()),
    }
}

fn pod_row(pod: &PodSummary) -> Result<PodRow, RowError> {
    let bad = |problem: String| RowError {
        kind: "Pod",
        name: format!("{}/{}", pod.namespace, pod.name),
        problem,
    };
    let ready = parse_ready(&pod.ready)
        .ok_or_else(|| bad(format!("ready count {:?} is not ready/total", pod.ready)))?;
    let ready = with_spec_total(ready, &pod.containers).ok_or_else(|| {
        bad(format!(
            "ready count {:?} exceeds its containers",
            pod.ready
        ))
    })?;
    let restarts = u32::try_from(pod.restarts)
        .map_err(|_| bad(format!("restart count {} is negative", pod.restarts)))?;
    let created = match pod.created.as_deref() {
        None | Some("") => None,
        Some(text) => Some(
            parse_time(text)
                .ok_or_else(|| bad(format!("creation time {text:?} is not RFC 3339")))?,
        ),
    };
    Ok(PodRow {
        namespace: pod.namespace.clone(),
        name: pod.name.clone(),
        phase: pod_phase(&pod.phase),
        status: pod.status.clone(),
        ready,
        restarts,
        node: Some(pod.node.clone()).filter(|n| !n.is_empty()),
        created,
    })
}

/// Converts one srelens update to rows sorted by (namespace, name) (rule A7). srelens sorts by
/// name then namespace, which is not the order the list shows.
fn pod_rows(pods: &[PodSummary]) -> Result<Vec<PodRow>, RowError> {
    let mut rows = pods.iter().map(pod_row).collect::<Result<Vec<_>, _>>()?;
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(rows)
}

fn namespace_row(ns: &NamespaceSummary) -> Result<NamespaceRow, RowError> {
    let created = if ns.created_at.is_empty() {
        None
    } else {
        Some(parse_time(&ns.created_at).ok_or_else(|| RowError {
            kind: "Namespace",
            name: ns.name.clone(),
            problem: format!("creation time {:?} is not RFC 3339", ns.created_at),
        })?)
    };
    Ok(NamespaceRow {
        name: ns.name.clone(),
        phase: namespace_phase(&ns.status),
        created,
    })
}

/// Converts one srelens update to rows sorted by name (rule A7).
fn namespace_rows(namespaces: &[NamespaceSummary]) -> Result<Vec<NamespaceRow>, RowError> {
    let mut rows = namespaces
        .iter()
        .map(namespace_row)
        .collect::<Result<Vec<_>, _>>()?;
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}

/// Marker prefix srelens puts on an error that needs an interactive sign-in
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

/// Sorts a srelens or kube-rs error string into a [`QueryErrorKind`] and the text safe to show.
///
/// Message shapes (derived): srelens `connect.rs` (rev e46211d0) for kubeconfig and client
/// construction errors, `watch.rs` `is_permanent_watch_error` for the only error a running
/// watch returns (text containing "forbidden", case-insensitively), `kube-client` 4.2.1
/// `error.rs` and `client/auth/mod.rs` for the `Display` of connection and auth errors, and
/// `kube-core` `Status` (`code: 401` in its `Debug` part, as `kube::Error::Api` prints it).
/// Anything not recognised is [`QueryErrorKind::Other`], never guessed.
fn classify_watch_error(message: &str) -> (QueryErrorKind, String) {
    let lower = message.to_ascii_lowercase();
    if lower.contains("forbidden") {
        return (QueryErrorKind::Forbidden, message.to_owned());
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

fn query_error(target: &Target, message: &str) -> QueryError {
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
    use crate::backend::Slot;
    use lens_core::{Clock, Freshness, QueryResult};
    use std::io::Write;

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> SystemTime {
            UNIX_EPOCH + Duration::from_hours(500_000)
        }
    }

    fn pod(ns: &str, name: &str) -> PodSummary {
        PodSummary {
            name: name.to_owned(),
            namespace: ns.to_owned(),
            phase: "Running".to_owned(),
            ready: "1/2".to_owned(),
            restarts: 3,
            node: "node-a".to_owned(),
            created: Some("2026-01-02T03:04:05Z".to_owned()),
            age: String::new(),
            created_at: String::new(),
            image: String::new(),
            waiting_reason: String::new(),
            status: "Running".to_owned(),
            pod_ip: String::new(),
            cpu_req_millicores: 0,
            cpu_lim_millicores: 0,
            mem_req_mib: 0,
            mem_lim_mib: 0,
            cpu_lim_all: false,
            mem_lim_all: false,
            containers: Vec::new(),
        }
    }

    fn target() -> Target {
        Target {
            context: ContextId("ctx-a".to_owned()),
            namespace: None,
            kind: "Pod".to_owned(),
            name: None,
        }
    }

    #[test]
    fn ready_text_parses_both_numbers() {
        // provenance: derived from srelens summarise_pod (workloads.rs, rev e46211d0), which
        // writes `format!("{ready_count}/{total}")` with ready <= total.
        assert_eq!(parse_ready("1/2"), Some(ReadyCount { ready: 1, total: 2 }));
        assert_eq!(parse_ready("0/0"), Some(ReadyCount { ready: 0, total: 0 }));
    }

    #[test]
    fn unreadable_ready_text_is_refused() {
        // provenance: derived from rule A1: a count that cannot be read exactly is not guessed.
        for text in ["", "1", "1/", "/2", "a/b", "-1/2", "1/2/3", "3/2", " 1/2"] {
            assert_eq!(parse_ready(text), None, "{text:?}");
        }
    }

    #[test]
    fn rfc3339_times_parse_to_the_exact_second() {
        // provenance: derived by hand. 2026-01-02T03:04:05Z is 20_455 days after 1970-01-01
        // (56 years x 365 + 14 leap days (1972..=2024) = 20_454 days to 2026-01-01, plus 1 day)
        // = 20_455 x 86_400 = 1_767_312_000 s, plus 3h 4m 5s = 11_045 s: 1_767_323_045.
        let t = parse_time("2026-01-02T03:04:05Z");
        assert_eq!(t, Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045)));
    }

    #[test]
    fn an_offset_is_applied_not_dropped() {
        // provenance: derived from RFC 3339 section 5.6: +05:30 means local time is ahead of UTC.
        assert_eq!(parse_time("1970-01-01T05:30:00+05:30"), Some(UNIX_EPOCH));
    }

    #[test]
    fn a_bad_time_is_refused() {
        // provenance: derived from rule A1.
        assert_eq!(parse_time("yesterday"), None);
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn phases_keep_unknown_values() {
        // provenance: derived from Kubernetes PodPhase constants (core/v1 types.go): Pending,
        // Running, Succeeded, Failed, Unknown; NamespacePhase: Active, Terminating.
        assert_eq!(pod_phase("Succeeded"), PodPhase::Succeeded);
        assert_eq!(pod_phase("Odd"), PodPhase::Other("Odd".to_owned()));
        assert_eq!(namespace_phase("Terminating"), NamespacePhase::Terminating);
        assert_eq!(
            namespace_phase("Odd"),
            NamespacePhase::Other("Odd".to_owned())
        );
    }

    #[test]
    fn a_pod_summary_becomes_a_row() {
        // provenance: derived from the field meanings in srelens PodSummary (workloads.rs); the
        // fixture is fictional.
        let row = pod_row(&pod("shop", "api-1")).expect("row");
        assert_eq!(row.namespace, "shop");
        assert_eq!(row.ready, ReadyCount { ready: 1, total: 2 });
        assert_eq!(row.restarts, 3);
        assert_eq!(row.node.as_deref(), Some("node-a"));
        assert_eq!(
            row.created,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    fn container(name: &str, kind: &str) -> srelens_kube::workloads::PodContainer {
        srelens_kube::workloads::PodContainer {
            name: name.to_owned(),
            kind: kind.to_owned(),
            state: "unknown".to_owned(),
            reason: String::new(),
            exit_code: None,
            ready: false,
            restarts: 0,
            image: "registry.example.com/app:1".to_owned(),
        }
    }

    #[test]
    fn a_new_pod_counts_its_spec_containers_not_its_statuses() {
        // provenance: derived from kubectl's printer (pkg/printers/internalversion/printers.go
        // printPod: READY is `readyContainers/len(pod.Spec.Containers)`) and srelens
        // summarise_pod, which counts statuses and so reports "0/0" before the kubelet reports.
        // Two app containers and one init container: the total is 2.
        let mut p = pod("shop", "api-1");
        p.ready = "0/0".to_owned();
        p.containers = vec![
            container("a", "app"),
            container("b", "app"),
            container("i", "init"),
        ];
        assert_eq!(
            pod_row(&p).expect("row").ready,
            ReadyCount { ready: 0, total: 2 }
        );
        // More ready than containers is contradictory, so the update is refused.
        p.ready = "3/3".to_owned();
        assert!(pod_row(&p).is_err());
    }

    #[test]
    fn an_unscheduled_pod_has_no_node_and_no_time_is_none() {
        // provenance: derived from summarise_pod: node is "" when spec.nodeName is unset, and
        // `created` is None without a creationTimestamp.
        let mut p = pod("shop", "api-1");
        p.node = String::new();
        p.created = None;
        let row = pod_row(&p).expect("row");
        assert_eq!(row.node, None);
        assert_eq!(row.created, None);
    }

    #[test]
    fn a_pod_that_cannot_be_read_exactly_fails_the_update() {
        // provenance: derived from rule A1 and the module doc.
        let mut p = pod("shop", "api-1");
        p.restarts = -1;
        let err = pod_rows(&[pod("shop", "ok"), p]).expect_err("negative restarts");
        assert!(err.to_string().contains("shop/api-1"), "{err}");
        let mut p = pod("shop", "api-2");
        p.ready = "x".to_owned();
        assert!(pod_rows(&[p]).is_err());
        let mut p = pod("shop", "api-3");
        p.created = Some("soon".to_owned());
        assert!(pod_rows(&[p]).is_err());
    }

    #[test]
    fn pod_rows_sort_by_namespace_then_name() {
        // provenance: derived from rule A7. srelens orders by name then namespace
        // (watch.rs object_key), so `a/zed` must come before `b/alpha`.
        let rows = pod_rows(&[pod("b", "alpha"), pod("a", "zed"), pod("a", "beta")]).expect("rows");
        let order: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.namespace.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(order, [("a", "beta"), ("a", "zed"), ("b", "alpha")]);
    }

    #[test]
    fn namespaces_convert_and_sort() {
        // provenance: derived from srelens summarise_namespace (watch.rs): status defaults to
        // "Active"; created_at is "" without a timestamp.
        let ns = |name: &str, status: &str, at: &str| NamespaceSummary {
            name: name.to_owned(),
            status: status.to_owned(),
            age: String::new(),
            created_at: at.to_owned(),
        };
        let rows = namespace_rows(&[
            ns("zeta", "Active", ""),
            ns("alpha", "Terminating", "1970-01-01T00:01:00Z"),
        ])
        .expect("rows");
        assert_eq!(rows[0].name, "alpha");
        assert_eq!(rows[0].phase, NamespacePhase::Terminating);
        assert_eq!(rows[0].created, Some(UNIX_EPOCH + Duration::from_secs(60)));
        assert_eq!(rows[1].created, None);
        assert!(namespace_rows(&[ns("x", "Active", "bad")]).is_err());
    }

    fn kind_of(message: &str) -> QueryErrorKind {
        classify_watch_error(message).0
    }

    #[test]
    fn forbidden_is_found_in_any_case() {
        // provenance: derived from srelens is_permanent_watch_error (watch.rs:117), which tests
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
        // provenance: derived from kube-client 4.2.1 client/auth/mod.rs error strings and srelens
        // auth_resolver.rs NEEDS_CLUSTER_LOGIN marker; kube-core Status Debug prints `code: 401`.
        for m in [
            "NEEDS_CLUSTER_LOGIN:key-1:ctx-a",
            "ApiError: Unauthorized: Unauthorized (Status { code: 401, .. })",
            "auth error: unable to run auth exec: No such file or directory",
            "exec plugin 'cloud-login' was not found on srelens's PATH (/usr/bin): x",
            "failed OIDC: refresh token expired",
        ] {
            assert_eq!(kind_of(m), QueryErrorKind::AuthExpired, "{m}");
        }
    }

    #[test]
    fn a_bare_number_is_not_a_sign_in_failure() {
        // provenance: derived from the srelens comment on is_permanent_watch_error: a bare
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
        // provenance: derived from srelens connect.rs (rev e46211d0) format strings.
        for m in [
            "context 'ctx-a' not found in kubeconfig",
            "context 'ctx-a' has no cluster/user",
            "context 'ctx-a' is missing its cluster or user here",
            "Pinned context is unavailable or ambiguous",
            "Failed to infer configuration: x",
            // kube-client 4.2.1 config/mod.rs error strings; the first is what an unknown
            // context name produced when run against the pinned srelens.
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
        // provenance: derived from srelens connect.rs ("connection timed out") and kube-client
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
        // provenance: derived from rule B3 and lens_core::Target.
        let t = Target {
            namespace: Some("shop".to_owned()),
            ..target()
        };
        let err = query_error(&t, "pods is forbidden: nope");
        assert_eq!(err.target, t);
        assert_eq!(err.kind, QueryErrorKind::Forbidden);
    }

    fn sink<T>() -> (WatchSink<T>, Arc<Slot<T>>) {
        let slot = Slot::new();
        let sink = WatchSink::new(Arc::clone(&slot), Arc::new(FixedClock), Arc::new(|| {}));
        (sink, slot)
    }

    #[test]
    fn status_reconnecting_turns_a_live_list_stale() {
        // provenance: derived from rule A2 and the sink's contract.
        let (sink, slot) = sink::<PodRow>();
        sink.rows(Vec::new(), ResultScope::Complete);
        report_status(WatchStatus::Live, &sink);
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Value(s)) if s.freshness == Freshness::Live
        ));
        report_status(WatchStatus::Reconnecting, &sink);
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Value(s)) if matches!(s.freshness, Freshness::Stale { .. })
        ));
    }

    fn write_kubeconfig(dir: &std::path::Path, file: &str, yaml: &str) -> PathBuf {
        let path = dir.join(file);
        let mut f = std::fs::File::create(&path).expect("create");
        f.write_all(yaml.as_bytes()).expect("write");
        path
    }

    const KUBECONFIG: &str = "apiVersion: v1
kind: Config
current-context: ctx-b
clusters:
- name: cluster-a
  cluster: {server: 'https://10.0.0.1:6443'}
- name: cluster-b
  cluster: {server: 'https://10.0.0.2:6443'}
users:
- name: user-a
  user: {token: 'fictional-token-not-real'}
contexts:
- name: ctx-b
  context: {cluster: cluster-b, user: user-a, namespace: shop}
- name: ctx-a
  context: {cluster: cluster-a, user: user-a}
";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lens-api-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn contexts_are_listed_from_files_without_a_cluster() {
        // provenance: derived from the kubeconfig format (kubernetes.io "Organizing Cluster
        // Access Using kubeconfig Files"): fields are copied from the file just written.
        let dir = scratch("list");
        let path = write_kubeconfig(&dir, "config", KUBECONFIG);
        let list = SrelensBackend::new(vec![path.clone()])
            .list_contexts()
            .expect("contexts");
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, ContextId("ctx-a".to_owned()));
        assert_eq!(list[0].namespace, None);
        assert!(!list[0].is_current);
        assert_eq!(list[1].id, ContextId("ctx-b".to_owned()));
        assert_eq!(list[1].namespace.as_deref(), Some("shop"));
        assert_eq!(list[1].server, "https://10.0.0.2:6443");
        assert_eq!(list[1].user, "user-a");
        assert!(list[1].is_current);
        assert_eq!(list[1].source, path);
    }

    #[test]
    fn no_file_is_no_kubeconfig() {
        // provenance: derived from BackendError::NoKubeconfig's doc.
        let missing = PathBuf::from("/nonexistent-lens-dir/config");
        let err = SrelensBackend::new(vec![missing.clone()])
            .list_contexts()
            .expect_err("no file");
        assert_eq!(
            err,
            BackendError::NoKubeconfig {
                looked_in: vec![missing]
            }
        );
        assert!(matches!(
            SrelensBackend::new(Vec::new()).list_contexts(),
            Err(BackendError::NoKubeconfig { .. })
        ));
    }

    #[test]
    fn a_broken_file_is_named_without_quoting_it() {
        // provenance: derived from rule D7: a parse error can quote credentials.
        let dir = scratch("broken");
        let path = write_kubeconfig(&dir, "config", "contexts: [token: hunter2-fictional");
        let err = SrelensBackend::new(vec![path])
            .list_contexts()
            .expect_err("broken");
        std::fs::remove_dir_all(&dir).ok();
        match err {
            BackendError::Kubeconfig { message, .. } => assert!(!message.contains("hunter2")),
            BackendError::NoKubeconfig { .. } => panic!("wrong error"),
        }
    }

    #[tokio::test]
    async fn an_unknown_context_reports_a_typed_failure_without_network() {
        // provenance: derived from srelens connect.rs: an unknown context yields the string
        // "context '<name>' not found in kubeconfig" before any connection is attempted.
        let dir = scratch("watch");
        let path = write_kubeconfig(&dir, "config", KUBECONFIG);
        let backend = SrelensBackend::new(vec![path]);
        let (sink, slot) = sink::<PodRow>();
        backend
            .watch_pods(
                ContextId("no-such".to_owned()),
                NamespaceScope::One("shop".to_owned()),
                sink,
            )
            .await;
        std::fs::remove_dir_all(&dir).ok();
        match slot.latest().as_deref() {
            Some(QueryResult::Error(e)) => {
                assert_eq!(e.kind, QueryErrorKind::BadKubeconfig, "{e}");
                assert_eq!(e.target.kind, "Pod");
                assert_eq!(e.target.namespace.as_deref(), Some("shop"));
                assert_eq!(e.target.context, ContextId("no-such".to_owned()));
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }
}
