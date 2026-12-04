//! Every wired method, run against a context the kubeconfig does not have. lensai answers with
//! text before any connection is made, so each method must turn it into its own typed failure
//! (rules A1, E4). Hermetic: a scratch kubeconfig, no network, no cluster.

use super::KubeBackend;
use super::test_support::{FixedClock, KUBECONFIG, scratch, sink, write_kubeconfig};
use crate::backend::ClusterBackend;
use crate::logs::{LogRequest, LogStream};
use lensai_core::{
    Action, ActionOutcome, ContextId, DeploymentRow, NamespaceScope, NodeRow, ObjectRef,
    QueryError, QueryErrorKind, QueryResult, ResourceKind, StreamState,
};
use lensai_core::{Clock, SystemClock};
use std::sync::Arc;

fn backend(name: &str) -> (KubeBackend, std::path::PathBuf) {
    backend_with_clock(name, Arc::new(SystemClock))
}

fn backend_with_clock(name: &str, clock: Arc<dyn Clock>) -> (KubeBackend, std::path::PathBuf) {
    let dir = scratch(name);
    let path = write_kubeconfig(&dir, "config", KUBECONFIG);
    (KubeBackend::new_with_clock(vec![path], clock), dir)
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

/// provenance: derived from upstream `connect.rs` and kube-client 4.2.1 `config/mod.rs`: an unknown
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
        timestamps: false,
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

fn deployment() -> ObjectRef {
    ObjectRef {
        kind: ResourceKind::Deployment,
        name: "checkout-api".to_owned(),
        ..pod()
    }
}

fn node() -> ObjectRef {
    ObjectRef {
        context: missing(),
        namespace: None,
        kind: ResourceKind::Node,
        name: "node-a".to_owned(),
    }
}

#[tokio::test]
async fn every_wave_3_action_fails_typed_against_an_unknown_context() {
    // provenance: as `assert_bad_kubeconfig`. Each action must reach the client cache, get the
    // typed failure, and neither invent a version nor claim a change.
    let (backend, dir) = backend_with_clock("offline-wave3-actions", Arc::new(FixedClock));
    let cases = [
        (
            Action::ScaleDeployment { replicas: 2 },
            deployment(),
            "Deployment",
        ),
        (Action::RestartDeployment, deployment(), "Deployment"),
        (Action::CordonNode, node(), "Node"),
        (Action::UncordonNode, node(), "Node"),
        (Action::DrainNode, node(), "Node"),
    ];
    for (action, object, kind) in cases {
        let prepared = backend.prepare(&action, &object).await;
        assert_bad_kubeconfig(&prepared.expect_err("no version without a server"), kind);
        let outcome = backend.execute(&action, &object, "48213").await;
        let ActionOutcome::Failed(error) = outcome else {
            panic!("expected Failed for {action:?}, got {outcome:?}");
        };
        assert_bad_kubeconfig(&error, kind);
        let unversioned = backend.execute(&action, &object, "").await;
        let ActionOutcome::Failed(error) = unversioned else {
            panic!("expected Failed for {action:?}, got {unversioned:?}");
        };
        assert!(error.message.contains("no resource version"), "{error}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_scale_the_api_field_cannot_hold_is_refused_before_any_client_is_built() {
    // provenance: derived from the Deployment reference: `spec.replicas` is an int32 (rule A8).
    // The context does not exist, so a call that reached the client cache would say
    // BadKubeconfig instead.
    let (backend, dir) = backend("offline-scale-overflow");
    let action = Action::ScaleDeployment {
        replicas: 2_147_483_648,
    };
    let prepared = backend.prepare(&action, &deployment()).await;
    let outcome = backend.execute(&action, &deployment(), "48213").await;
    std::fs::remove_dir_all(&dir).ok();
    let error = prepared.expect_err("refused");
    assert_eq!(error.kind, QueryErrorKind::Other);
    assert!(error.message.contains("nothing was changed"), "{error}");
    let ActionOutcome::Failed(error) = outcome else {
        panic!("expected Failed, got {outcome:?}");
    };
    assert!(error.message.contains("2147483648"), "{error}");
}

#[tokio::test]
async fn the_deployment_and_node_watches_fail_typed() {
    let (backend, dir) = backend("offline-wave3-watches");
    let (deployments, deployment_slot) = sink::<DeploymentRow>();
    backend
        .watch_deployments(
            missing(),
            NamespaceScope::One("shop".to_owned()),
            deployments,
        )
        .await;
    let (nodes, node_slot) = sink::<NodeRow>();
    backend.watch_nodes(missing(), nodes).await;
    std::fs::remove_dir_all(&dir).ok();
    let latest = deployment_slot.latest();
    let Some(QueryResult::Error(error)) = latest.as_deref() else {
        panic!("expected a failure, got {latest:?}");
    };
    assert_bad_kubeconfig(error, "Deployment");
    assert_eq!(error.target.namespace.as_deref(), Some("shop"));
    let latest = node_slot.latest();
    let Some(QueryResult::Error(error)) = latest.as_deref() else {
        panic!("expected a failure, got {latest:?}");
    };
    assert_bad_kubeconfig(error, "Node");
    assert_eq!(error.target.namespace, None);
}

#[test]
fn the_restart_stamp_comes_from_the_clock_the_backend_was_built_with() {
    // derived: `FixedClock` is 500_000 hours after the epoch, 1_800_000_000 s, which is
    // 2027-01-15T08:00:00Z (1_800_000_000 / 86_400 = 20_833 days and 8 h after 1970-01-01; day
    // 20_833 is 2027-01-15). The stamp is what `kubectl rollout restart` writes: RFC 3339 UTC to
    // the second. A backend built with `new` reads the system clock, which is not that instant.
    let (injected, dir) = backend_with_clock("offline-injected-clock", Arc::new(FixedClock));
    let stamp = super::patch_actions::restart_stamp(injected.clock.now()).expect("stamp");
    assert_eq!(stamp, "2027-01-15T08:00:00Z");
    let (system, other) = backend("offline-system-clock");
    assert_ne!(system.clock.now(), injected.clock.now());
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&other).ok();
}
