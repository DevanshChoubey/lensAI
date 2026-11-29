//! Port forwards: which ready pod to forward to, and the transport of one connection
//! (rules A1, D2, D4).
//!
//! - A Pod target is itself when it is ready. A Service target is the pods its `EndpointSlices`
//!   list as ready (`discovery.k8s.io/v1`, labelled `kubernetes.io/service-name`); the Service is
//!   read first, so a missing service is an error and not "no ready pod".
//! - `remote_port` is the port in the pod, as for `kubectl port-forward pod/...`. For a Service
//!   target the caller gives the pod's port, not the Service's `port`: the frozen
//!   `port_forward` interface carries no Service port to translate.
//! - One call carries one local connection. Dropping the future aborts the WebSocket task.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::classify::query_error;
use super::kube_error::call;
use super::write_error::describe;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use lens_core::{ObjectRef, QueryError, QueryErrorKind, ResourceKind, Target};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::k8s_openapi::api::core::v1::{Pod, Service};
use srelens_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use srelens_kube::kube::api::{ListParams, Portforwarder};
use srelens_kube::kube::{Api, Client};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;

/// How long to wait for the pod's side to report its error after the connection ended.
const ERROR_WAIT: Duration = Duration::from_secs(1);
/// The label every `EndpointSlice` carries naming its Service.
const SERVICE_NAME_LABEL: &str = "kubernetes.io/service-name";

fn failure(target: &Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: message.into(),
    }
}

/// A name that can go into a label selector value: DNS-label characters only.
fn selector_safe(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// Whether the pod is ready to take connections: not terminating, running, and with its `Ready`
/// condition true.
pub(super) fn pod_ready(pod: &Pod) -> bool {
    if pod.metadata.deletion_timestamp.is_some() {
        return false;
    }
    let Some(status) = pod.status.as_ref() else {
        return false;
    };
    status.phase.as_deref() == Some("Running")
        && status
            .conditions
            .iter()
            .flatten()
            .any(|c| c.type_ == "Ready" && c.status == "True")
}

/// The sorted, de-duplicated names of the pods in `namespace` that the slices list as ready.
///
/// An endpoint counts when its `ready` condition is true or absent (the API says a nil `ready`
/// "should be interpreted as true"), it is not `terminating`, and it points at a Pod of this
/// namespace.
pub(super) fn ready_pods(slices: &[EndpointSlice], namespace: &str) -> Vec<String> {
    let names: BTreeSet<&str> = slices
        .iter()
        .flat_map(|slice| &slice.endpoints)
        .filter(|endpoint| {
            let conditions = endpoint.conditions.as_ref();
            conditions.and_then(|c| c.ready) != Some(false)
                && conditions.and_then(|c| c.terminating) != Some(true)
        })
        .filter_map(|endpoint| endpoint.target_ref.as_ref())
        .filter(|target| {
            target.kind.as_deref() == Some("Pod")
                && target.namespace.as_deref().is_none_or(|ns| ns == namespace)
        })
        .filter_map(|target| target.name.as_deref())
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

async fn pods_behind(
    cache: Arc<ClientCache>,
    target: ObjectRef,
) -> Result<Vec<String>, QueryError> {
    let shown = target_of(&target);
    let Some(namespace) = target.namespace.as_deref() else {
        return Err(failure(
            &shown,
            format!("a {} needs a namespace", target.kind),
        ));
    };
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    if target.kind == ResourceKind::Pod {
        pod_target(client, namespace, &target, &shown).await
    } else if target.kind == ResourceKind::Service {
        service_target(client, namespace, &target, &shown).await
    } else {
        Err(failure(
            &shown,
            format!(
                "a port can be forwarded to a pod or a service, not a {}",
                target.kind
            ),
        ))
    }
}

async fn pod_target(
    client: Client,
    namespace: &str,
    target: &ObjectRef,
    shown: &Target,
) -> Result<Vec<String>, QueryError> {
    let api: Api<Pod> = Api::namespaced(client, namespace);
    match call(api.get_opt(&target.name)).await {
        Ok(Some(pod)) if pod_ready(&pod) => Ok(vec![target.name.clone()]),
        Ok(Some(_)) => Ok(Vec::new()),
        Ok(None) => Err(failure(
            shown,
            format!("pod {} no longer exists", target.name),
        )),
        Err(error) => Err(describe(&error, shown)),
    }
}

async fn service_target(
    client: Client,
    namespace: &str,
    target: &ObjectRef,
    shown: &Target,
) -> Result<Vec<String>, QueryError> {
    if !selector_safe(&target.name) {
        return Err(failure(
            shown,
            format!("{:?} is not a service name", target.name),
        ));
    }
    let services: Api<Service> = Api::namespaced(client.clone(), namespace);
    match call(services.get_opt(&target.name)).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Err(failure(
                shown,
                format!("service {} no longer exists", target.name),
            ));
        }
        Err(error) => return Err(describe(&error, shown)),
    }
    let slices: Api<EndpointSlice> = Api::namespaced(client, namespace);
    let params = ListParams::default().labels(&format!("{SERVICE_NAME_LABEL}={}", target.name));
    let list = call(slices.list(&params))
        .await
        .map_err(|e| describe(&e, shown))?;
    Ok(ready_pods(&list.items, namespace))
}

/// The ready pods behind `target`, sorted by name.
pub(super) fn forward_pods(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
) -> BoxFuture<Result<Vec<String>, QueryError>> {
    Box::pin(pods_behind(cache, target.clone()))
}

/// Aborts the forwarder's WebSocket task when the connection ends or the future is dropped.
struct Aborting(Portforwarder);

impl Drop for Aborting {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn carry(
    cache: Arc<ClientCache>,
    pod: ObjectRef,
    remote_port: u16,
    mut local: TcpStream,
) -> Result<(), QueryError> {
    let shown = target_of(&pod);
    let Some(namespace) = pod.namespace.as_deref() else {
        return Err(failure(&shown, "a pod needs a namespace"));
    };
    let client = cache
        .get(&pod.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api: Api<Pod> = Api::namespaced(client, namespace);
    let forwarder = call(api.portforward(&pod.name, &[remote_port]))
        .await
        .map_err(|e| describe(&e, &shown))?;
    let mut guard = Aborting(forwarder);
    let (Some(mut upstream), Some(pod_error)) = (
        guard.0.take_stream(remote_port),
        guard.0.take_error(remote_port),
    ) else {
        return Err(failure(
            &shown,
            "the port-forward returned no stream for the port",
        ));
    };
    let copied = tokio::io::copy_bidirectional(&mut local, &mut upstream).await;
    drop(upstream);
    // The pod's side reports why it could not use the port (nothing listening, for example); its
    // error channel closes when the connection task ends. `guard` aborts the task on return.
    let said = tokio::time::timeout(ERROR_WAIT, pod_error)
        .await
        .ok()
        .flatten();
    match (said, copied) {
        (Some(message), _) if !message.is_empty() => Err(failure(
            &shown,
            format!("the pod could not use port {remote_port}: {message}"),
        )),
        (_, Err(io)) => Err(failure(
            &shown,
            format!("the connection to port {remote_port} broke: {io}"),
        )),
        (_, Ok(_)) => Ok(()),
    }
}

/// Carries one local connection to `remote_port` of `pod` until either side closes.
pub(super) fn port_forward(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
    remote_port: u16,
    stream: TcpStream,
) -> BoxFuture<Result<(), QueryError>> {
    Box::pin(carry(cache, pod.clone(), remote_port, stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use srelens_kube::k8s_openapi::serde_json::{self, json};

    fn slices(value: serde_json::Value) -> Vec<EndpointSlice> {
        serde_json::from_value(value).expect("slices")
    }

    fn pod(value: serde_json::Value) -> Pod {
        serde_json::from_value(value).expect("pod")
    }

    #[test]
    fn a_service_forwards_to_the_pods_its_slices_list_as_ready() {
        // provenance: derived from the Kubernetes API reference, EndpointSlice v1: `endpoints[]`
        // with `conditions.ready` ("A nil value should be interpreted as true"),
        // `conditions.terminating` and `targetRef` (an ObjectReference)
        // (https://kubernetes.io/docs/reference/kubernetes-api/service-resources/
        // endpoint-slice-v1/, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it). Names and addresses are fictional.
        let list = slices(json!([
            {"addressType": "IPv4", "endpoints": [
                {"addresses": ["10.0.0.5"], "conditions": {"ready": true},
                 "targetRef": {"kind": "Pod", "namespace": "shop", "name": "api-b"}},
                {"addresses": ["10.0.0.4"],
                 "targetRef": {"kind": "Pod", "namespace": "shop", "name": "api-a"}},
                {"addresses": ["10.0.0.6"], "conditions": {"ready": false},
                 "targetRef": {"kind": "Pod", "namespace": "shop", "name": "api-notready"}},
                {"addresses": ["10.0.0.7"], "conditions": {"ready": true, "terminating": true},
                 "targetRef": {"kind": "Pod", "namespace": "shop", "name": "api-going"}}
            ]},
            {"addressType": "IPv4", "endpoints": [
                {"addresses": ["10.0.0.5"], "conditions": {"ready": true},
                 "targetRef": {"kind": "Pod", "namespace": "shop", "name": "api-b"}},
                {"addresses": ["10.0.0.8"], "conditions": {"ready": true},
                 "targetRef": {"kind": "Node", "name": "node-a"}},
                {"addresses": ["10.0.0.9"], "conditions": {"ready": true},
                 "targetRef": {"kind": "Pod", "namespace": "other", "name": "api-elsewhere"}},
                {"addresses": ["10.0.0.10"], "conditions": {"ready": true}}
            ]}
        ]));
        // Sorted, de-duplicated; not-ready, terminating, non-pod, other-namespace and
        // target-less endpoints are left out.
        assert_eq!(ready_pods(&list, "shop"), ["api-a", "api-b"]);
        assert_eq!(ready_pods(&[], "shop"), Vec::<String>::new());
    }

    #[test]
    fn a_pod_is_ready_only_when_running_with_its_ready_condition_true() {
        // provenance: derived from the Kubernetes API reference, Pod v1 `status.phase` and
        // `status.conditions[]` (`type: Ready`, `status: "True"`), and `metadata.deletionTimestamp`
        // (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/
        // #PodStatus, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it).
        let ready = json!({"status": {"phase": "Running",
            "conditions": [{"type": "Ready", "status": "True"}]}});
        assert!(pod_ready(&pod(ready)));
        let not_ready = json!({"status": {"phase": "Running",
            "conditions": [{"type": "Ready", "status": "False"}]}});
        assert!(!pod_ready(&pod(not_ready)));
        let pending = json!({"status": {"phase": "Pending",
            "conditions": [{"type": "Ready", "status": "True"}]}});
        assert!(!pod_ready(&pod(pending)));
        let deleting = json!({"metadata": {"deletionTimestamp": "2026-11-29T10:00:00Z"},
            "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}});
        assert!(!pod_ready(&pod(deleting)));
        assert!(!pod_ready(&pod(json!({}))));
    }

    #[test]
    fn only_dns_characters_reach_the_label_selector() {
        // provenance: derived from the Kubernetes naming rules (a Service name is a DNS label)
        // and the label-selector grammar, where `,`, `=`, `!` and spaces are operators.
        assert!(selector_safe("payments-gateway"));
        for bad in ["", "a,b=c", "a=b", "a b", "a!=b"] {
            assert!(!selector_safe(bad), "{bad:?}");
        }
    }
}
