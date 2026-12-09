//! The snapshot read against a fake API server. Provenance: `derived` from the Kubernetes docs
//! (field selector `type=Warning` on events; list responses carry full objects with
//! `managedFields`), read 2026-12-09. Names are fictional.

#![allow(clippy::doc_markdown, reason = "provenance text quotes field names")]

use kubecortex_core::{ContextId, QueryResult, ReadScope, ResourceKind, ResultScope};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::test_support::fake_api_raw;
use serde_json::json;

#[tokio::test]
async fn full_objects_and_warnings_come_back_a_refused_kind_is_named_and_secrets_are_never_asked_for()
 {
    let (client, seen) = fake_api_raw(|s| match s.path.as_str() {
        "/apis/apps/v1/deployments" => (
            200,
            json!({"apiVersion": "apps/v1", "kind": "DeploymentList", "metadata": {},
            "items": [{"metadata": {"name": "api", "namespace": "shop", "managedFields": [{"manager": "helm"}]},
                "spec": {"replicas": 2}}]}),
        ),
        "/api/v1/events" => (
            200,
            json!({"apiVersion": "v1", "kind": "EventList", "metadata": {}, "items": []}),
        ),
        "/api/v1/pods" => (
            403,
            json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": 403, "reason": "Forbidden", "message": "no"}),
        ),
        _ => (
            200,
            json!({"apiVersion": "v1", "kind": "List", "metadata": {}, "items": []}),
        ),
    });
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent"));
    cache.preload("c", client).await;
    let r = super::object_snapshots(cache, ContextId("c".to_owned()), ReadScope::All).await;
    let QueryResult::Value(s) = r else {
        panic!("not a value")
    };
    assert_eq!(s.value.len(), 1);
    assert_eq!(s.value[0].0.kind, ResourceKind::Deployment);
    assert_eq!(s.value[0].1["spec"]["replicas"], 2);
    assert_eq!(
        s.value[0].1["metadata"]["managedFields"][0]["manager"],
        "helm"
    );
    let ResultScope::Partial { missing } = s.scope else {
        panic!("complete")
    };
    assert!(missing[0].starts_with("Pod: "), "{missing:?}");
    let seen = seen.lock().expect("log");
    assert!(seen.iter().all(|r| !r.path.contains("secrets")));
    let events = seen
        .iter()
        .find(|r| r.path == "/api/v1/events")
        .expect("events asked");
    assert!(
        events.query.contains("fieldSelector=type%3DWarning")
            || events.query.contains("fieldSelector=type=Warning"),
        "{}",
        events.query
    );
}
