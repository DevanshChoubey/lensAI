//! Every wired method, run against a context the kubeconfig does not have. srelens answers with
//! text before any connection is made, so each method must turn it into its own typed failure
//! (rules A1, E4). Hermetic: a scratch kubeconfig, no network, no cluster.

use super::SrelensBackend;
use super::test_support::{KUBECONFIG, scratch, sink, write_kubeconfig};
use crate::backend::ClusterBackend;
use crate::logs::{LogRequest, LogStream};
use lens_core::{
    Action, ActionOutcome, ContextId, NamespaceScope, ObjectRef, QueryError, QueryErrorKind,
    QueryResult, ResourceKind, StreamState,
};
use std::sync::Arc;

fn backend(name: &str) -> (SrelensBackend, std::path::PathBuf) {
    let dir = scratch(name);
    let path = write_kubeconfig(&dir, "config", KUBECONFIG);
    (SrelensBackend::new(vec![path]), dir)
}

fn missing() -> ContextId {
    ContextId("no-such".to_owned())
}

fn pod() -> ObjectRef {
    ObjectRef {
        context: missing(),
        namespace: Some("shop".to_owned()),
        kind: ResourceKind::Pod,
        name: "api-1".to_owned(),
    }
}

/// provenance: derived from srelens `connect.rs` and kube-client 4.2.1 `config/mod.rs`: an unknown
/// context name is reported as text ("failed to load current context" / "not found in
/// kubeconfig") before any connection; both read as an unusable kubeconfig entry.
fn assert_bad_kubeconfig(error: &QueryError, kind: &str) {
    assert_eq!(error.kind, QueryErrorKind::BadKubeconfig, "{error}");
    assert_eq!(error.target.kind, kind);
    assert_eq!(error.target.context, missing());
}

#[tokio::test]
async fn prepare_and_execute_fail_typed_and_never_invent_a_version() {
    let (backend, dir) = backend("offline-actions");
    let prepared = backend.prepare(&Action::DeletePod, &pod()).await;
    let outcome = backend.execute(&Action::DeletePod, &pod(), "48213").await;
    let unversioned = backend.execute(&Action::DeletePod, &pod(), "").await;
    std::fs::remove_dir_all(&dir).ok();
    assert_bad_kubeconfig(&prepared.expect_err("no version without a server"), "Pod");
    let ActionOutcome::Failed(error) = outcome else {
        panic!("expected Failed, got {outcome:?}");
    };
    assert_bad_kubeconfig(&error, "Pod");
    // Without a version the delete is refused before any client is built (rule A5).
    let ActionOutcome::Failed(error) = unversioned else {
        panic!("expected Failed, got {unversioned:?}");
    };
    assert!(error.message.contains("no resource version"), "{error}");
}

#[tokio::test]
async fn one_shot_reads_fail_typed() {
    let (backend, dir) = backend("offline-reads");
    let detail = backend.get_pod(&missing(), "shop", "api-1").await;
    let yaml = backend.get_yaml(&pod()).await;
    std::fs::remove_dir_all(&dir).ok();
    let QueryResult::Error(error) = detail else {
        panic!("expected an error, got {detail:?}");
    };
    assert_bad_kubeconfig(&error, "Pod");
    let QueryResult::Error(error) = yaml else {
        panic!("expected an error, got {yaml:?}");
    };
    assert_bad_kubeconfig(&error, "Pod");
}

#[tokio::test]
async fn the_events_watch_fails_typed() {
    let (backend, dir) = backend("offline-events");
    let (sink, slot) = sink();
    backend
        .watch_events(
            missing(),
            NamespaceScope::One("shop".to_owned()),
            Some(pod()),
            sink,
        )
        .await;
    std::fs::remove_dir_all(&dir).ok();
    let latest = slot.latest();
    let Some(QueryResult::Error(error)) = latest.as_deref() else {
        panic!("expected a failure, got {latest:?}");
    };
    assert_bad_kubeconfig(error, "Event");
    assert_eq!(error.target.namespace.as_deref(), Some("shop"));
}

#[tokio::test]
async fn the_log_stream_fails_typed() {
    let (backend, dir) = backend("offline-logs");
    let request = LogRequest {
        context: missing(),
        namespace: "shop".to_owned(),
        pod: "api-1".to_owned(),
        container: None,
        previous: false,
        tail_lines: None,
    };
    // No runtime handle: the stream does not spawn, so the future is driven here.
    let mut future = None;
    let stream = LogStream::spawn(
        None,
        16,
        Arc::new(|| {}),
        |sink| {
            let f = backend.stream_logs(request, sink);
            future = Some(f);
            Box::pin(async {})
        },
        tracing::Span::none(),
    );
    future.expect("started").await;
    std::fs::remove_dir_all(&dir).ok();
    let state = stream.state();
    let StreamState::Failed(error) = state else {
        panic!("expected Failed, got {state:?}");
    };
    assert_bad_kubeconfig(&error, "Pod");
}
