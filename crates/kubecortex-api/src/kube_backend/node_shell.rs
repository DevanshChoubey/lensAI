//! The node shell's debug pod: create (with a server dry run), delete and list (rules A4, A5).
//!
//! The pod's spec, labels and namespace come from `NodeShellSpec::manifest` (the plan:
//! privileged, `hostPID`, `hostNetwork`, `hostIPC`, pinned with `nodeName`, in `kube-system`,
//! labelled `app.kubernetes.io/managed-by=kubecortex` and `kubecortex/node-shell=<node>`).
//!
//! Delete is bound to what was created: the UID the server returned when this backend created the
//! pod is remembered ([`CreatedPods`]) and sent as `preconditions.uid`, so a pod that someone else
//! made under the same name, or a pod made again after ours was deleted, is not deleted. A pod
//! this backend did not create (a leftover from an earlier run) has no remembered UID and is
//! refused: it goes through `Api::prepare(Action::DeletePod)` like any pod.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::classify::query_error;
use super::convert::system_time;
use super::kube_error::{CallError, call};
use super::patch_actions::FIELD_MANAGER;
use super::reads::read_scoped;
use super::write_error::describe;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::node_shell::{
    LEGACY_NODE_SHELL_PAIRS, MANAGED_BY_LABEL, MANAGED_BY_VALUE, NODE_SHELL_LABEL,
    NODE_SHELL_NAMESPACE, NodeShellSpec,
};
use kubecortex_core::{
    ContextId, DryRun, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    ResultScope, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::k8s_openapi::serde_json;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::{DeleteParams, ListParams, PostParams, Preconditions};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The grace period of the debug pod's delete. Its process is `sleep infinity` as PID 1, which
/// ignores SIGTERM, so the default 30 seconds would be spent waiting for nothing. One second is
/// not a forced delete: the kubelet still stops the container and the API server still waits for
/// it.
const DELETE_GRACE_SECONDS: u32 = 1;

/// The UIDs of the debug pods this backend created and has not deleted, by context and name.
/// The namespace is always `kube-system`.
#[derive(Debug, Default, Clone)]
pub(super) struct CreatedPods(Arc<Mutex<BTreeMap<(String, String), String>>>);

impl CreatedPods {
    fn remember(&self, context: &ContextId, name: &str, uid: String) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.insert((context.0.clone(), name.to_owned()), uid);
    }

    fn uid_of(&self, pod: &ObjectRef) -> Option<String> {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(&(pod.context.0.clone(), pod.name.clone())).cloned()
    }

    fn forget(&self, pod: &ObjectRef) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.remove(&(pod.context.0.clone(), pod.name.clone()));
    }
}

fn failure(target: &Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: message.into(),
    }
}

/// The pod a spec creates, as the typed object the API takes.
pub(super) fn pod_of(spec: &NodeShellSpec) -> Result<Pod, String> {
    let json = serde_json::to_value(spec.manifest())
        .map_err(|_| "the debug pod could not be written".to_owned())?;
    serde_json::from_value(json).map_err(|e| format!("the debug pod is not a valid pod: {e}"))
}

/// The label selector that finds the debug pods this app made: both labels present.
pub(super) fn leftover_selector() -> String {
    format!("{MANAGED_BY_LABEL}={MANAGED_BY_VALUE},{NODE_SHELL_LABEL}")
}

/// The selectors for debug pods older builds made, one per name the app had before.
pub(super) fn legacy_leftover_selectors() -> Vec<String> {
    LEGACY_NODE_SHELL_PAIRS
        .iter()
        .map(|(managed_by, label)| format!("{MANAGED_BY_LABEL}={managed_by},{label}"))
        .collect()
}

/// The pod's node-shell label value under the current pair of labels, else a pre-rename pair.
/// Each pair counts only whole: the managed-by value and the node-shell label of the same name.
fn node_label(pod: &Pod) -> Option<&String> {
    let labels = pod.metadata.labels.as_ref()?;
    let managed = labels.get(MANAGED_BY_LABEL)?.as_str();
    if managed == MANAGED_BY_VALUE {
        return labels.get(NODE_SHELL_LABEL);
    }
    LEGACY_NODE_SHELL_PAIRS
        .iter()
        .find(|(value, _)| *value == managed)
        .and_then(|(_, label)| labels.get(*label))
}

/// Whether `pod` is a debug pod this app made: in `kube-system`, with the managed-by label at its
/// value and the node-shell label present, under the current names or the pre-rename ones.
pub(super) fn is_node_shell_pod(pod: &Pod) -> bool {
    pod.metadata.namespace.as_deref() == Some(NODE_SHELL_NAMESPACE) && node_label(pod).is_some()
}

fn create_params(dry_run: bool) -> PostParams {
    PostParams {
        dry_run,
        field_manager: Some(FIELD_MANAGER.to_owned()),
    }
}

/// Whether a dry run's response shows the pod that was asked for (fail closed, rule A4).
fn shows_the_pod(created: &Pod, spec: &NodeShellSpec) -> Result<(), String> {
    let name_ok = created.metadata.name.as_deref() == Some(spec.name.as_str());
    let pinned = created
        .spec
        .as_ref()
        .is_some_and(|s| s.node_name.as_deref() == Some(spec.node.as_str()));
    if name_ok && pinned {
        Ok(())
    } else {
        Err(format!(
            "the server's dry run response does not show pod {} pinned to node {}",
            spec.name, spec.node
        ))
    }
}

async fn create(
    cache: Arc<ClientCache>,
    created_pods: CreatedPods,
    spec: NodeShellSpec,
    dry_run: bool,
) -> Result<DryRun, QueryError> {
    let object = spec.pod();
    let shown = target_of(&object);
    let pod = pod_of(&spec).map_err(|m| failure(&shown, m))?;
    let client = cache
        .get(&spec.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api: Api<Pod> = Api::namespaced(client, NODE_SHELL_NAMESPACE);
    match call(api.create(&create_params(dry_run), &pod)).await {
        Ok(created) if dry_run => Ok(match shows_the_pod(&created, &spec) {
            Ok(()) => DryRun::Accepted {
                summary: format!(
                    "Server dry run accepted: pod {} would be created in {NODE_SHELL_NAMESPACE} \
                     on node {}, running image {}",
                    spec.name, spec.node, spec.image
                ),
            },
            Err(reason) => DryRun::NotOffered { reason },
        }),
        // The pod exists now: whatever the response shows, it must be reported as created so
        // that it is cleaned up.
        Ok(created) => {
            if let Some(uid) = created.metadata.uid {
                created_pods.remember(&spec.context, &spec.name, uid);
            } else {
                // Without the UID the delete cannot be bound; it will refuse and the pod is
                // offered as a leftover.
                tracing::warn!("the server created the debug pod without a uid");
            }
            Ok(DryRun::Accepted {
                summary: format!(
                    "Pod {} created in {NODE_SHELL_NAMESPACE} on node {}",
                    spec.name, spec.node
                ),
            })
        }
        Err(error) if error.server_answered() => Ok(DryRun::Rejected(describe(&error, &shown))),
        Err(error) => {
            let mut failure = describe(&error, &shown);
            if !dry_run {
                failure.message = format!(
                    "{}. The pod may or may not have been created: if it was, it is listed as a \
                     leftover node-shell pod.",
                    failure.message
                );
            }
            Err(failure)
        }
    }
}

/// Creates the debug pod, or with `dry_run` asks the server whether it would accept it.
pub(super) fn create_node_shell_pod(
    cache: Arc<ClientCache>,
    created_pods: &CreatedPods,
    spec: &NodeShellSpec,
    dry_run: bool,
) -> BoxFuture<Result<DryRun, QueryError>> {
    Box::pin(create(cache, created_pods.clone(), spec.clone(), dry_run))
}

/// The options of the delete: bound to the pod's UID, with a short grace period.
pub(super) fn delete_params(uid: &str) -> DeleteParams {
    DeleteParams {
        grace_period_seconds: Some(DELETE_GRACE_SECONDS),
        preconditions: Some(Preconditions {
            uid: Some(uid.to_owned()),
            resource_version: None,
        }),
        ..DeleteParams::default()
    }
}

async fn delete(
    cache: Arc<ClientCache>,
    created_pods: CreatedPods,
    pod: ObjectRef,
) -> Result<(), QueryError> {
    let shown = target_of(&pod);
    if pod.kind != ResourceKind::Pod || pod.namespace.as_deref() != Some(NODE_SHELL_NAMESPACE) {
        return Err(failure(
            &shown,
            format!(
                "only node-shell debug pods in {NODE_SHELL_NAMESPACE} are deleted here; \
                 nothing was changed"
            ),
        ));
    }
    let Some(uid) = created_pods.uid_of(&pod) else {
        return Err(failure(
            &shown,
            format!(
                "pod {} was not created by this session, so this delete is not bound to it; \
                 delete it as a leftover node-shell pod instead",
                pod.name
            ),
        ));
    };
    let client = cache
        .get(&pod.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api: Api<Pod> = Api::namespaced(client, NODE_SHELL_NAMESPACE);
    match call(api.delete(&pod.name, &delete_params(&uid))).await {
        Ok(_) => {
            created_pods.forget(&pod);
            Ok(())
        }
        // Already gone: what a delete is for is true.
        Err(error) if error.status_code() == Some(404) => {
            created_pods.forget(&pod);
            Ok(())
        }
        Err(error) => Err(delete_failure(&error, &shown, &pod.name)),
    }
}

/// A failed delete as the app shows it. A 409 here is the UID precondition failing: another pod
/// now has the name.
fn delete_failure(error: &CallError, shown: &Target, name: &str) -> QueryError {
    let mut described = describe(error, shown);
    if error.status_code() == Some(409) {
        described.message = format!(
            "pod {name} is not the pod that was created (its uid differs), so it was not deleted"
        );
    }
    described
}

/// Deletes the debug pod this backend created, bound to the UID the server gave it.
pub(super) fn delete_node_shell_pod(
    cache: Arc<ClientCache>,
    created_pods: &CreatedPods,
    pod: &ObjectRef,
) -> BoxFuture<Result<(), QueryError>> {
    Box::pin(delete(cache, created_pods.clone(), pod.clone()))
}

/// The leftover pod as the app lists it.
pub(super) fn leftover_of(context: &ContextId, pod: &Pod) -> Option<kubecortex_core::NodeShellPod> {
    let name = pod.metadata.name.clone()?;
    let node = node_label(pod)?.clone();
    Some(kubecortex_core::NodeShellPod {
        context: context.clone(),
        namespace: pod
            .metadata
            .namespace
            .clone()
            .unwrap_or_else(|| NODE_SHELL_NAMESPACE.to_owned()),
        name,
        node,
        created: pod
            .metadata
            .creation_timestamp
            .as_ref()
            .and_then(|t| system_time(t.0)),
    })
}

async fn list(
    cache: Arc<ClientCache>,
    context: ContextId,
) -> QueryResult<Vec<kubecortex_core::NodeShellPod>> {
    let shown = Target {
        context: context.clone(),
        namespace: Some(NODE_SHELL_NAMESPACE.to_owned()),
        kind: "Pod".to_owned(),
        name: None,
    };
    let client = match cache.get(&context.0).await {
        Ok(client) => client,
        Err(message) => return QueryResult::Error(query_error(&shown, &message)),
    };
    let api: Api<Pod> = Api::namespaced(client, NODE_SHELL_NAMESPACE);
    // One list per label pair: a selector cannot OR two keys, and pods an older build made carry
    // the pre-rename pair. Either list failing fails the whole answer (never a partial list
    // shown as complete).
    let mut found = Vec::new();
    let mut selectors = vec![leftover_selector()];
    selectors.extend(legacy_leftover_selectors());
    for selector in selectors {
        let params = ListParams::default().labels(&selector);
        match call(api.list(&params)).await {
            Ok(list) => found.extend(
                list.items
                    .iter()
                    .filter(|pod| is_node_shell_pod(pod))
                    .filter_map(|pod| leftover_of(&context, pod)),
            ),
            Err(error) => return QueryResult::Error(describe(&error, &shown)),
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.dedup_by(|a, b| a.name == b.name);
    read_scoped(found, ResultScope::Complete)
}

/// Lists the debug pods this app made in `kube-system` of `context`.
pub(super) fn list_node_shell_pods(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeShellPod>>> {
    Box::pin(list(cache, context.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::kube::core::Request;

    fn spec() -> NodeShellSpec {
        NodeShellSpec {
            context: ContextId("ctx-a".to_owned()),
            node: "node-a".to_owned(),
            name: "lens-node-shell-node-a".to_owned(),
            image: "busybox:1.36".to_owned(),
        }
    }

    #[test]
    fn the_pod_is_privileged_on_the_host_namespaces_and_pinned_to_the_node() {
        // provenance: derived from docs/plans/wave-5.md "Node shell" (privileged, hostPID,
        // hostNetwork, hostIPC, `nodeName`, `kube-system`, the two labels) and the Kubernetes
        // API reference, Pod v1 `spec.hostPID`, `spec.hostNetwork`, `spec.hostIPC`,
        // `spec.nodeName`, `containers[].securityContext.privileged`
        // (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/,
        // page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it). Node and image names are fictional.
        let pod = pod_of(&spec()).expect("pod");
        assert_eq!(pod.metadata.namespace.as_deref(), Some("kube-system"));
        assert_eq!(pod.metadata.name.as_deref(), Some("lens-node-shell-node-a"));
        let labels = pod.metadata.labels.expect("labels");
        assert_eq!(
            labels
                .get("app.kubernetes.io/managed-by")
                .map(String::as_str),
            Some("kubecortex")
        );
        assert_eq!(
            labels.get("kubecortex/node-shell").map(String::as_str),
            Some("node-a")
        );
        let spec = pod.spec.expect("spec");
        assert_eq!(spec.node_name.as_deref(), Some("node-a"));
        assert_eq!(spec.host_pid, Some(true));
        assert_eq!(spec.host_network, Some(true));
        assert_eq!(spec.host_ipc, Some(true));
        assert_eq!(spec.restart_policy.as_deref(), Some("Never"));
        let container = spec.containers.first().expect("container");
        assert_eq!(container.name, "shell");
        assert_eq!(container.image.as_deref(), Some("busybox:1.36"));
        assert_eq!(container.stdin, Some(true));
        assert_eq!(container.tty, Some(true));
        assert_eq!(
            container
                .security_context
                .as_ref()
                .and_then(|c| c.privileged),
            Some(true)
        );
    }

    #[test]
    fn a_create_posts_to_kube_system_with_dry_run_all_and_the_field_manager() {
        // provenance: derived from the Kubernetes API reference, "create a Pod":
        // `POST /api/v1/namespaces/{namespace}/pods` with query parameters `dryRun` (`All`) and
        // `fieldManager` (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/
        // pod-v1/#create-create-a-pod, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it), and kube-core 4.2.1 `Request::create`.
        let request = Request::new("/api/v1/namespaces/kube-system/pods");
        let dry = request
            .create(&create_params(true), vec![])
            .expect("request");
        let real = request
            .create(&create_params(false), vec![])
            .expect("request");
        assert_eq!(dry.method().as_str(), "POST");
        let dry_uri = dry.uri().to_string();
        assert!(
            dry_uri.starts_with("/api/v1/namespaces/kube-system/pods?"),
            "{dry_uri}"
        );
        assert!(dry_uri.contains("dryRun=All"), "{dry_uri}");
        assert!(dry_uri.contains("fieldManager=kubecortex"), "{dry_uri}");
        assert!(!real.uri().to_string().contains("dryRun"));
    }

    #[test]
    fn a_delete_is_bound_to_the_uid_with_a_short_grace_period() {
        // provenance: derived from the Kubernetes API reference, DeleteOptions
        // (`preconditions.uid`, `gracePeriodSeconds`; a uid that does not match fails the delete
        // with 409 Conflict, https://kubernetes.io/docs/reference/kubernetes-api/common-
        // parameters/common-parameters/ and meta/v1 DeleteOptions, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it), and from
        // kube-core 4.2.1 `Request::delete`, which sends the options as the request body.
        let request = Request::new("/api/v1/namespaces/kube-system/pods");
        let built = request
            .delete("lens-node-shell-node-a", &delete_params("uid-1"))
            .expect("request");
        assert_eq!(built.method().as_str(), "DELETE");
        let body: serde_json::Value = serde_json::from_slice(built.body()).expect("json");
        assert_eq!(body["preconditions"]["uid"], "uid-1");
        assert_eq!(body["gracePeriodSeconds"], 1);
        assert!(body["preconditions"].get("resourceVersion").is_none());
    }

    fn pod_with(namespace: &str, labels: &serde_json::Value) -> Pod {
        serde_json::from_value(serde_json::json!({
            "metadata": {"name": "lens-node-shell-node-a", "namespace": namespace, "labels": labels,
                         "creationTimestamp": "2026-11-29T10:00:00Z"}
        }))
        .expect("pod")
    }

    #[test]
    fn only_a_pod_with_both_labels_in_kube_system_counts_as_ours() {
        // provenance: derived from docs/plans/wave-5.md "Node shell" (the labels and the
        // namespace) and rule A4 (a delete is bound to what was created).
        let ours = serde_json::json!({"app.kubernetes.io/managed-by": "kubecortex",
                                      "kubecortex/node-shell": "node-a"});
        assert!(is_node_shell_pod(&pod_with("kube-system", &ours)));
        assert!(!is_node_shell_pod(&pod_with("default", &ours)));
        for labels in [
            serde_json::json!({"kubecortex/node-shell": "node-a"}),
            serde_json::json!({"app.kubernetes.io/managed-by": "helm", "kubecortex/node-shell": "node-a"}),
            serde_json::json!({"app.kubernetes.io/managed-by": "kubecortex"}),
            serde_json::json!({}),
        ] {
            assert!(
                !is_node_shell_pod(&pod_with("kube-system", &labels)),
                "{labels}"
            );
        }
    }

    #[test]
    fn a_leftover_is_listed_with_its_node_and_creation_time() {
        // provenance: derived from docs/plans/wave-5.md (the node is the label's value) and
        // meta/v1 ObjectMeta `creationTimestamp` (RFC 3339); the expected seconds are worked out
        // from the date below.
        let labels = serde_json::json!({"app.kubernetes.io/managed-by": "kubecortex",
                                        "kubecortex/node-shell": "node-a"});
        let found = leftover_of(
            &ContextId("ctx-a".to_owned()),
            &pod_with("kube-system", &labels),
        )
        .expect("leftover");
        assert_eq!(found.node, "node-a");
        assert_eq!(found.namespace, "kube-system");
        assert_eq!(found.name, "lens-node-shell-node-a");
        let seconds = found
            .created
            .expect("created")
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after the epoch")
            .as_secs();
        // 2026-11-29: days from 1970-01-01 = 56 years * 365 + 14 leap days (1972..=2024) +
        // 332 days into 2026 (Jan 31, Feb 28, Mar 31, Apr 30, May 31, Jun 30, Jul 31, Aug 31,
        // Sep 30, Oct 31 = 304, plus 28 days of November) = 20_440 + 14 + 332 = 20_786;
        // times 86_400 plus 10 hours.
        assert_eq!(seconds, 20_786 * 86_400 + 10 * 3_600);
    }

    #[test]
    fn a_pod_an_older_build_made_still_counts_as_ours_and_is_listed() {
        // provenance: derived from the rename task: pods the old build made carry
        // `app.kubernetes.io/managed-by=lens-oss` and `lens-oss/node-shell=<node>`, and must
        // still be found so they are cleaned. A mix of old and new labels was never written, so
        // it is not ours.
        let old = serde_json::json!({"app.kubernetes.io/managed-by": "lens-oss",
                                     "lens-oss/node-shell": "node-b"});
        let pod = pod_with("kube-system", &old);
        assert!(is_node_shell_pod(&pod));
        assert!(!is_node_shell_pod(&pod_with("default", &old)));
        let found = leftover_of(&ContextId("ctx-a".to_owned()), &pod).expect("leftover");
        assert_eq!(found.node, "node-b");
        for mixed in [
            serde_json::json!({"app.kubernetes.io/managed-by": "kubecortex", "lens-oss/node-shell": "node-b"}),
            serde_json::json!({"app.kubernetes.io/managed-by": "lens-oss", "kubecortex/node-shell": "node-b"}),
            serde_json::json!({"lens-oss/node-shell": "node-b"}),
        ] {
            assert!(
                !is_node_shell_pod(&pod_with("kube-system", &mixed)),
                "{mixed}"
            );
        }
        assert_eq!(
            legacy_leftover_selectors(),
            [
                "app.kubernetes.io/managed-by=lensai,lensai/node-shell",
                "app.kubernetes.io/managed-by=lens-oss,lens-oss/node-shell",
            ]
        );
    }

    #[test]
    fn a_pod_lensai_made_still_counts_as_ours_and_is_listed() {
        // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI. Existing users must not
        // lose anything: debug pods lensAI made carry `app.kubernetes.io/managed-by=lensai` and
        // `lensai/node-shell=<node>`, so they are still found and can be cleaned. A mix of the
        // lensai and kubecortex labels was never written, so it is not ours.
        let old = serde_json::json!({"app.kubernetes.io/managed-by": "lensai",
                                     "lensai/node-shell": "node-c"});
        let pod = pod_with("kube-system", &old);
        assert!(is_node_shell_pod(&pod));
        let found = leftover_of(&ContextId("ctx-a".to_owned()), &pod).expect("leftover");
        assert_eq!(found.node, "node-c");
        for mixed in [
            serde_json::json!({"app.kubernetes.io/managed-by": "kubecortex", "lensai/node-shell": "node-c"}),
            serde_json::json!({"app.kubernetes.io/managed-by": "lensai", "kubecortex/node-shell": "node-c"}),
        ] {
            assert!(
                !is_node_shell_pod(&pod_with("kube-system", &mixed)),
                "{mixed}"
            );
        }
        assert_eq!(
            legacy_leftover_selectors(),
            [
                "app.kubernetes.io/managed-by=lensai,lensai/node-shell",
                "app.kubernetes.io/managed-by=lens-oss,lens-oss/node-shell",
            ]
        );
    }

    #[test]
    fn the_leftover_selector_needs_both_labels() {
        // provenance: derived from the Kubernetes labels and selectors docs: `key=value` matches
        // a value and a bare `key` means the label exists
        // (https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/
        // #set-based-requirement, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it); `,` is a logical AND.
        assert_eq!(
            leftover_selector(),
            "app.kubernetes.io/managed-by=kubecortex,kubecortex/node-shell"
        );
    }

    #[test]
    fn a_dry_run_response_for_another_pod_is_not_a_dry_run() {
        // provenance: derived from rule A4 (fail closed): the summary is built only from a
        // response that shows the pod pinned to the node.
        let good: Pod = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "lens-node-shell-node-a"},
            "spec": {"nodeName": "node-a", "containers": []}
        }))
        .expect("pod");
        assert!(shows_the_pod(&good, &spec()).is_ok());
        let moved: Pod = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "lens-node-shell-node-a"},
            "spec": {"nodeName": "node-b", "containers": []}
        }))
        .expect("pod");
        assert!(shows_the_pod(&moved, &spec()).is_err());
    }

    #[test]
    fn the_remembered_uid_is_per_context_and_name_and_forgotten_after_a_delete() {
        // provenance: derived from rule A5 (a delete is bound to what was created) and the
        // module doc: the UID comes from the create's response and is used once.
        let pods = CreatedPods::default();
        let pod = spec().pod();
        assert_eq!(pods.uid_of(&pod), None);
        pods.remember(&pod.context, &pod.name, "uid-1".to_owned());
        assert_eq!(pods.uid_of(&pod).as_deref(), Some("uid-1"));
        let other_context = ObjectRef {
            context: ContextId("ctx-b".to_owned()),
            ..pod.clone()
        };
        assert_eq!(pods.uid_of(&other_context), None);
        pods.forget(&pod);
        assert_eq!(pods.uid_of(&pod), None);
    }

    #[tokio::test]
    async fn a_delete_of_a_pod_this_session_did_not_create_sends_nothing() {
        // provenance: derived from rule A5 and A4: with no remembered UID the delete cannot be
        // bound, so it is refused before any cluster call (the cache has no kubeconfig, so a
        // call would fail differently); and a pod outside `kube-system` is never touched.
        let cache = kubecortex_kube::client_cache::ClientCache::new_many(Vec::new());
        let pod = spec().pod();
        let error = delete(Arc::clone(&cache), CreatedPods::default(), pod.clone())
            .await
            .expect_err("refused");
        assert!(
            error.message.contains("was not created by this session"),
            "{}",
            error.message
        );
        let elsewhere = ObjectRef {
            namespace: Some("default".to_owned()),
            ..pod
        };
        let error = delete(cache, CreatedPods::default(), elsewhere)
            .await
            .expect_err("refused");
        assert!(
            error.message.contains("only node-shell debug pods"),
            "{}",
            error.message
        );
    }
}
