//! Pins the Wave 3 stubs: until the srelens task wires them, deployments, nodes and their
//! actions answer with an honest "not wired" and never touch a cluster (rules A1, A4). Delete
//! this file when the Wave 3 srelens task lands (as Wave 2 task G did with its stubs test).
//! Hermetic: no kubeconfig is read and no client is built.

use super::SrelensBackend;
use super::test_support::sink;
use crate::backend::ClusterBackend;
use lens_core::{
    Action, ActionOutcome, ContextId, NamespaceScope, ObjectRef, QueryResult, ResourceKind,
};

fn target(kind: ResourceKind, namespace: Option<&str>) -> ObjectRef {
    ObjectRef {
        context: ContextId("ctx-a".to_owned()),
        namespace: namespace.map(str::to_owned),
        kind,
        name: "x".to_owned(),
    }
}

fn assert_not_wired<T: std::fmt::Debug>(latest: Option<std::sync::Arc<QueryResult<Vec<T>>>>) {
    let latest = latest.expect("a result was reported");
    let QueryResult::Unsupported { reason } = latest.as_ref() else {
        panic!("expected Unsupported, got {latest:?}");
    };
    assert!(reason.contains("not wired in this build yet"), "{reason}");
}

#[tokio::test]
async fn the_deployment_and_node_watches_report_unsupported_not_an_empty_list() {
    // provenance: derived from rule A1 (unsupported is never an empty list) and the stub
    // contract above.
    let backend = SrelensBackend::new(Vec::new());
    let (deployments, slot) = sink();
    let watch = backend.watch_deployments(
        ContextId("ctx-a".to_owned()),
        NamespaceScope::All,
        deployments,
    );
    let (nodes, node_slot) = sink();
    let node_watch = backend.watch_nodes(ContextId("ctx-a".to_owned()), nodes);
    // Each future reports on its first poll and then pends forever.
    let polled = tokio::time::timeout(std::time::Duration::from_millis(50), async {
        tokio::join!(watch, node_watch)
    })
    .await;
    assert!(polled.is_err(), "the watches must stay open");
    assert_not_wired(slot.latest());
    assert_not_wired(node_slot.latest());
}

#[tokio::test]
async fn the_new_actions_fail_without_reaching_a_cluster() {
    // provenance: derived from rule A4: nothing is sent without a dry run, and the stubs have
    // none, so prepare errors and execute fails; no client is built (the backend has no
    // kubeconfig, so a real attempt would say BadKubeconfig instead).
    let backend = SrelensBackend::new(Vec::new());
    let cases = [
        (
            Action::ScaleDeployment { replicas: 2 },
            target(ResourceKind::Deployment, Some("shop")),
        ),
        (
            Action::RestartDeployment,
            target(ResourceKind::Deployment, Some("shop")),
        ),
        (Action::CordonNode, target(ResourceKind::Node, None)),
        (Action::UncordonNode, target(ResourceKind::Node, None)),
        (Action::DrainNode, target(ResourceKind::Node, None)),
    ];
    for (action, object) in cases {
        let error = backend
            .prepare(&action, &object)
            .await
            .expect_err("prepare must not invent a version");
        assert!(
            error.message.contains("not wired in this build yet"),
            "{error}"
        );
        assert!(error.message.contains(action.verb()), "{error}");
        let outcome = backend.execute(&action, &object, "48213").await;
        let ActionOutcome::Failed(error) = outcome else {
            panic!("expected Failed, got {outcome:?}");
        };
        assert!(error.message.contains("nothing was changed"), "{error}");
    }
}
