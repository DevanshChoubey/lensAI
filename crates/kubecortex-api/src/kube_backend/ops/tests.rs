//! provenance: derived from the Kubernetes API reference (`DeleteOptions`, `PodMetricsList`, `Status`)
//! and API conventions (409 conflict, 404 not found). Answers come from a fake API server; how a
//! real one words them is pending. Objects are fictional.
use super::pods::{debug_body, end_of, now_of, start_of};
use super::*;
use crate::ops::{DebugRequest, DebugStart, ExecEnd};
use kubecortex_core::{ContextId, DryRun, ObjectRef, QueryErrorKind, QueryResult, ReadScope};
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::test_support::{Seen, fake_api_raw};
use serde_json::{Value, json};

fn target(kind: ResourceKind, name: &str) -> GatedPatchTarget {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: (kind != ResourceKind::Namespace).then(|| "shop".to_owned()),
        kind,
        name: name.into(),
    }
    .patch_target()
}

async fn cache_of(
    respond: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> Arc<ClientCache> {
    let (client, _) = fake_api_raw(respond);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    cache
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(kubecortex_core::SystemClock)
}

fn service() -> Value {
    json!({"apiVersion": "v1", "kind": "Service",
           "metadata": {"name": "api", "namespace": "shop", "resourceVersion": "41",
                        "finalizers": ["example.com/hold"]}})
}

fn status(code: u16, reason: &str) -> (u16, Value) {
    let body = json!({"apiVersion": "v1", "kind": "Status", "metadata": {}, "status": "Failure",
                      "message": "fictional", "reason": reason, "code": code});
    (code, body)
}

#[test]
fn a_delete_is_bound_to_the_version_and_takes_its_dependents() {
    // derived: meta/v1 DeleteOptions: a precondition that does not hold answers 409.
    let sent = serde_json::to_value(delete_params("41", true)).unwrap();
    assert_eq!(sent["preconditions"]["resourceVersion"], "41");
    assert_eq!(sent["propagationPolicy"], "Background");
    assert_eq!(sent["dryRun"], json!(["All"]));
    let real = serde_json::to_value(delete_params("41", false)).unwrap();
    assert!(real.get("dryRun").is_none());
}

#[tokio::test]
async fn preparing_a_delete_reads_the_object_then_dry_runs_it() {
    let cache = cache_of(|_| (200, service())).await;
    let target = target(ResourceKind::Service, "api");
    let preview = prepare(cache, clock(), ObjectOp::Delete, &target)
        .await
        .unwrap();
    assert_eq!(preview.resource_version, "41");
    assert_eq!(preview.facts.finalizers, ["example.com/hold"]);
    assert!(matches!(preview.dry_run, DryRun::Accepted { .. }));
}

#[tokio::test]
async fn a_delete_ends_as_done_waiting_moved_or_gone() {
    let run = |answer: (u16, Value)| async move {
        let cache = cache_of(move |_| answer.clone()).await;
        let target = target(ResourceKind::Service, "api");
        execute(cache, clock(), ObjectOp::Delete, &target, "41").await
    };
    let success =
        json!({"apiVersion": "v1", "kind": "Status", "metadata": {}, "status": "Success"});
    assert_eq!(
        run((200, success)).await,
        ActionOutcome::Done {
            summary: "Service api was deleted".into()
        }
    );
    let ActionOutcome::Partial { remaining, .. } = run((200, service())).await else {
        panic!("a finalizer is left");
    };
    assert_eq!(remaining, ["example.com/hold is removed"]);
    assert!(matches!(
        run(status(409, "Conflict")).await,
        ActionOutcome::Conflict { confirmed_version, .. } if confirmed_version == "41"
    ));
    let ActionOutcome::Failed(gone) = run(status(404, "NotFound")).await else {
        panic!("a missing object is a failure");
    };
    assert_eq!(gone.message, "Service api no longer exists");
    let ActionOutcome::Failed(denied) = run(status(403, "Forbidden")).await else {
        panic!("a refusal is a failure");
    };
    assert_eq!(denied.kind, QueryErrorKind::Forbidden);
}

#[tokio::test]
async fn without_a_version_nothing_is_sent() {
    let cache = cache_of(|_| panic!("no request may be made")).await;
    let target = target(ResourceKind::Service, "api");
    let outcome = execute(cache, clock(), ObjectOp::Delete, &target, "").await;
    assert!(matches!(outcome, ActionOutcome::Failed(_)));
}

fn pod(state: &Value) -> Pod {
    serde_json::from_value(json!({
        "metadata": {"name": "api-1", "uid": "u1", "resourceVersion": "7"},
        "spec": {
            "containers": [{"name": "api"}, {"name": "job"}],
            "initContainers": [{"name": "setup"}, {"name": "mesh", "restartPolicy": "Always"}],
            "ephemeralContainers": [{"name": "debugger-1"}]
        },
        "status": {
            "phase": "Running",
            "containerStatuses": [
                {"name": "api", "ready": true, "restartCount": 0, "image": "", "imageID": "",
                 "state": {"running": {}}}],
            "initContainerStatuses": [
                {"name": "mesh", "ready": true, "restartCount": 0, "image": "", "imageID": "",
                 "state": {"running": {}}}],
            "ephemeralContainerStatuses": [
                {"name": "debugger-1", "ready": false, "restartCount": 0, "image": "",
                 "imageID": "", "state": state}]
        }
    }))
    .unwrap()
}

#[test]
fn a_pods_containers_are_the_ones_that_can_run_a_command() {
    // derived: an init container with restartPolicy Always is a sidecar and keeps running
    // (kubernetes.io/docs/concepts/workloads/pods/sidecar-containers, read 2026-12-05).
    let now = now_of(&pod(&json!({})));
    let shown: Vec<_> = now
        .containers
        .iter()
        .map(|c| (c.name.as_str(), c.running))
        .collect();
    assert_eq!(shown, [("api", true), ("job", false), ("mesh", true)]);
    assert_eq!(now.debug_containers, ["debugger-1"]);
}

#[test]
fn a_debug_container_runs_cannot_be_pulled_or_is_waited_for() {
    let start = |state: Value| start_of(&pod(&state), "debugger-1");
    let waiting = |reason: &str| start(json!({"waiting": {"reason": reason}}));
    assert_eq!(start(json!({"running": {}})), Some(DebugStart::Running));
    assert_eq!(waiting("ContainerCreating"), None);
    assert_eq!(
        waiting("ImagePullBackOff"),
        Some(DebugStart::CannotPull("ImagePullBackOff".into()))
    );
    let ended = start(json!({"terminated": {"exitCode": 1, "reason": "Error"}}));
    assert!(matches!(ended, Some(DebugStart::Failed(_))));
}

#[test]
fn the_debug_patch_is_bound_to_the_pods_version() {
    let request = DebugRequest {
        pod: ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: Some("shop".into()),
            kind: ResourceKind::Pod,
            name: "api-1".into(),
        },
        image: "busybox:1.36".into(),
        sees: Some("api".into()),
    };
    let body = debug_body(&request, "debugger-2", "7");
    assert_eq!(body["metadata"]["resourceVersion"], "7");
    let added = &body["spec"]["ephemeralContainers"][0];
    assert_eq!(added["name"], "debugger-2");
    assert_eq!(added["image"], "busybox:1.36");
    assert_eq!(added["targetContainerName"], "api");
}

#[test]
fn how_a_command_ended_is_read_from_its_status() {
    // derived: the exec status channel carries a meta/v1 Status; a non-zero exit is a Failure
    // with a cause whose reason is ExitCode (k8s.io/apimachinery remotecommand constants).
    let end = |status: Value| end_of(Some(&serde_json::from_value(status).unwrap()));
    assert_eq!(end(json!({"status": "Success"})), ExecEnd::Exited(0));
    let exit = json!({"status": "Failure", "reason": "NonZeroExitCode",
                      "details": {"causes": [{"reason": "ExitCode", "message": "2"}]}});
    assert_eq!(end(exit), ExecEnd::Exited(2));
    let missing = "exec: \"tar\": executable file not found in $PATH";
    let failed = end(json!({"status": "Failure", "reason": "InternalError", "message": missing}));
    assert!(matches!(failed, ExecEnd::NotStarted(text) if text.contains("not found")));
    assert_eq!(end_of(None), ExecEnd::Lost);
}

fn metrics(name: &str, cpu: &str) -> Value {
    json!({"metadata": {"name": name, "namespace": "shop"}, "timestamp": "2026-12-05T10:00:00Z",
           "containers": [{"name": "api", "usage": {"cpu": cpu, "memory": "2Mi"}},
                          {"name": "mesh", "usage": {"cpu": "1m", "memory": "1Ki"}}]})
}

#[tokio::test]
async fn the_use_of_every_pod_is_read_in_one_call() {
    let cache = cache_of(|seen| {
        assert_eq!(
            seen.path,
            "/apis/metrics.k8s.io/v1beta1/namespaces/shop/pods"
        );
        (200, json!({"items": [metrics("api-1", "12m")]}))
    })
    .await;
    let context = ContextId("staging-eu".into());
    let QueryResult::Value(read) = pods_usage(cache, &context, ReadScope::One("shop".into())).await
    else {
        panic!("a value");
    };
    // derived: 12m + 1m; 2 x 1,048,576 + 1,024 bytes.
    let used: Vec<_> = read
        .value
        .iter()
        .map(|u| (u.cpu_millis, u.memory_bytes))
        .collect();
    assert_eq!(used, [(13, 2_098_176)]);
    assert_eq!(read.value[0].pod.name, "api-1");
}

#[tokio::test]
async fn no_metrics_server_no_access_and_a_bad_figure_are_not_zero() {
    let read = |answer: (u16, Value)| async move {
        let cache = cache_of(move |_| answer.clone()).await;
        pods_usage(cache, &ContextId("staging-eu".into()), ReadScope::All).await
    };
    assert!(matches!(
        read(status(404, "NotFound")).await,
        QueryResult::Unsupported { .. }
    ));
    let QueryResult::Error(denied) = read(status(403, "Forbidden")).await else {
        panic!("an error");
    };
    assert_eq!(denied.kind, QueryErrorKind::Forbidden);
    let QueryResult::Error(bad) = read((200, json!({"items": [metrics("api-1", "lots")]}))).await
    else {
        panic!("an error");
    };
    assert!(bad.message.contains("api-1"), "{bad:?}");
}
