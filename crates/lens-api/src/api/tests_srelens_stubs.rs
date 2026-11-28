//! Until Task G wires srelens actions and reads, the srelens backend must say so honestly
//! (rule A1): an error or "unsupported", never a made-up resource version or value. Task G
//! deletes this file when the real implementations land.

use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::SrelensBackend;
use lens_core::{
    Action, ActionOutcome, ContextId, NamespaceScope, ObjectRef, QueryErrorKind, QueryResult,
    ResourceKind, StreamState,
};
use std::sync::Arc;

fn pod() -> ObjectRef {
    ObjectRef {
        context: ContextId("kind-dev".to_owned()),
        namespace: Some("default".to_owned()),
        kind: ResourceKind::Pod,
        name: "web-1".to_owned(),
    }
}

#[test]
fn unwired_actions_fail_and_unwired_reads_are_unsupported() {
    // provenance: derived from rule A1 and A5: no placeholder version may reach a confirmation.
    let api = api_over(Arc::new(SrelensBackend::new(Vec::new())));
    let error = wait_ticket(api.prepare(Action::DeletePod, pod())).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Other);
    assert_eq!(error.target.name.as_deref(), Some("web-1"));
    assert!(error.message.contains("not wired"), "{error}");

    let result = wait_ticket(api.get_pod(&ContextId("kind-dev".to_owned()), "default", "web-1"));
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
    let result = wait_ticket(api.get_yaml(&pod()));
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );

    let events = api.watch_events(&ContextId("kind-dev".to_owned()), NamespaceScope::All, None);
    wait_until(|| events.latest().is_some());
    assert!(matches!(
        events.latest().as_deref(),
        Some(QueryResult::Unsupported { .. })
    ));

    let logs = api.stream_logs(crate::LogRequest {
        context: ContextId("kind-dev".to_owned()),
        namespace: "default".to_owned(),
        pod: "web-1".to_owned(),
        container: None,
        previous: false,
        tail_lines: None,
    });
    wait_until(|| matches!(logs.state(), StreamState::Failed(_)));
}

#[test]
fn an_unwired_execute_fails() {
    // provenance: derived from rule A1: an action that cannot run reports failure, not Done.
    use crate::ClusterBackend;
    let backend = SrelensBackend::new(Vec::new());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let outcome = runtime.block_on(backend.execute(&Action::DeletePod, &pod(), "1"));
    assert!(matches!(outcome, ActionOutcome::Failed(_)), "{outcome:?}");
}
