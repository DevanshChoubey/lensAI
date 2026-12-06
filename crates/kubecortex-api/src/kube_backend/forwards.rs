//! Port forwards: which ready pod to forward to, and the transport of one connection
//! (rules A1, D2, D4).
//!
//! - A Pod target is itself when it is ready. A Service target is the pods its `EndpointSlices`
//!   list as ready (`discovery.k8s.io/v1`, labelled `kubernetes.io/service-name`); the Service is
//!   read first, so a missing service is an error and not "no ready pod".
//! - For a Pod target `remote_port` is the pod's port, as for `kubectl port-forward pod/...`. For
//!   a Service target it is the Service's `port`, resolved the way `kubectl` does: the
//!   `ServicePort` with that `port` (none: an error naming the Service's ports), then its
//!   `targetPort` (absent: the same number; a number: that; a name: the pod's container port of
//!   that name, looked up in each chosen pod because pods can differ).
//! - One call carries one local connection. Dropping the future aborts the WebSocket task.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::classify::query_error;
use super::kube_error::call;
use super::write_error::describe;
use crate::actions::target_of;
use crate::backend::{BoxFuture, ForwardPod};
use kubecortex_core::{ObjectRef, QueryError, QueryErrorKind, ResourceKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::{Pod, Service};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kubecortex_kube::kube::api::{ListParams, Portforwarder};
use kubecortex_kube::kube::{Api, Client};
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

/// What a Service port's `targetPort` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TargetPort {
    /// A port number, the same in every pod.
    Number(u16),
    /// The name of a container port, whose number each pod says.
    Named(String),
}

fn port_number(value: i32) -> Option<u16> {
    u16::try_from(value).ok().filter(|port| *port != 0)
}

fn is_tcp(protocol: Option<&str>) -> bool {
    protocol.is_none_or(|p| p == "TCP")
}

/// Why a Service's port cannot be forwarded to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PortProblem {
    /// The Service has no TCP port with that number, so no retry can work (rule A1:
    /// `Unsupported`). The words name the ports it has.
    Missing(String),
    /// The Service's port entry is unusable (its `targetPort` is empty or out of range).
    Invalid(String),
}

impl PortProblem {
    /// The message, with the Service's ports where it names them.
    pub(super) fn message(&self) -> &str {
        match self {
            Self::Missing(m) | Self::Invalid(m) => m,
        }
    }

    /// The error kind it is reported as.
    pub(super) fn kind(&self) -> QueryErrorKind {
        match self {
            Self::Missing(_) => QueryErrorKind::Unsupported,
            Self::Invalid(_) => QueryErrorKind::Other,
        }
    }
}

/// The `targetPort` of the Service's TCP port numbered `port`, or why there is none.
pub(super) fn target_port(service: &Service, port: u16) -> Result<TargetPort, PortProblem> {
    let name = service.metadata.name.as_deref().unwrap_or("the service");
    let ports = service
        .spec
        .as_ref()
        .and_then(|s| s.ports.as_deref())
        .unwrap_or_default();
    let Some(found) = ports
        .iter()
        .find(|p| p.port == i32::from(port) && is_tcp(p.protocol.as_deref()))
    else {
        let have: Vec<String> = ports
            .iter()
            .map(|p| {
                let protocol = p.protocol.as_deref().unwrap_or("TCP");
                match p.name.as_deref().filter(|n| !n.is_empty()) {
                    Some(n) => format!("{}/{protocol} ({n})", p.port),
                    None => format!("{}/{protocol}", p.port),
                }
            })
            .collect();
        return Err(PortProblem::Missing(format!(
            "service {name} has no TCP port {port}; its ports are: {}",
            if have.is_empty() {
                "none".to_owned()
            } else {
                have.join(", ")
            }
        )));
    };
    match &found.target_port {
        None => Ok(TargetPort::Number(port)),
        Some(IntOrString::Int(n)) => port_number(*n).map(TargetPort::Number).ok_or_else(|| {
            PortProblem::Invalid(format!(
                "service {name} port {port} has the invalid targetPort {n}"
            ))
        }),
        Some(IntOrString::String(s)) if s.is_empty() => Err(PortProblem::Invalid(format!(
            "service {name} port {port} has an empty targetPort"
        ))),
        Some(IntOrString::String(s)) => Ok(TargetPort::Named(s.clone())),
    }
}

/// The number of the pod's TCP container port called `name`.
fn container_port_named(pod: &Pod, name: &str) -> Option<u16> {
    pod.spec
        .iter()
        .flat_map(|spec| &spec.containers)
        .flat_map(|container| container.ports.iter().flatten())
        .find(|p| p.name.as_deref() == Some(name) && is_tcp(p.protocol.as_deref()))
        .and_then(|p| port_number(p.container_port))
}

/// The port to connect to in `pod` for `target`, when it has one.
pub(super) fn pod_port(target: &TargetPort, pod: &Pod) -> Option<u16> {
    match target {
        TargetPort::Number(n) => Some(*n),
        TargetPort::Named(name) => container_port_named(pod, name),
    }
}

async fn pods_behind(
    cache: Arc<ClientCache>,
    target: ObjectRef,
    remote_port: u16,
) -> Result<Vec<ForwardPod>, QueryError> {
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
        pod_target(client, namespace, &target, remote_port, &shown).await
    } else if target.kind == ResourceKind::Service {
        service_target(client, namespace, &target, remote_port, &shown).await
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
    remote_port: u16,
    shown: &Target,
) -> Result<Vec<ForwardPod>, QueryError> {
    let api: Api<Pod> = Api::namespaced(client, namespace);
    match call(api.get_opt(&target.name)).await {
        Ok(Some(pod)) if pod_ready(&pod) => Ok(vec![ForwardPod {
            name: target.name.clone(),
            port: remote_port,
        }]),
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
    remote_port: u16,
    shown: &Target,
) -> Result<Vec<ForwardPod>, QueryError> {
    if !selector_safe(&target.name) {
        return Err(failure(
            shown,
            format!("{:?} is not a service name", target.name),
        ));
    }
    let services: Api<Service> = Api::namespaced(client.clone(), namespace);
    let wanted = match call(services.get_opt(&target.name)).await {
        Ok(Some(service)) => target_port(&service, remote_port).map_err(|problem| QueryError {
            kind: problem.kind(),
            ..failure(shown, problem.message())
        })?,
        Ok(None) => {
            return Err(failure(
                shown,
                format!("service {} no longer exists", target.name),
            ));
        }
        Err(error) => return Err(describe(&error, shown)),
    };
    let slices: Api<EndpointSlice> = Api::namespaced(client.clone(), namespace);
    let params = ListParams::default().labels(&format!("{SERVICE_NAME_LABEL}={}", target.name));
    let list = call(slices.list(&params))
        .await
        .map_err(|e| describe(&e, shown))?;
    let ready = ready_pods(&list.items, namespace);
    let port_name = match &wanted {
        TargetPort::Number(port) => {
            return Ok(ready
                .into_iter()
                .map(|name| ForwardPod { name, port: *port })
                .collect());
        }
        TargetPort::Named(name) => name,
    };
    // A named port is the pod's to say, so each ready pod is read and a pod without it is left out.
    let pods: Api<Pod> = Api::namespaced(client, namespace);
    let mut chosen = Vec::new();
    for name in &ready {
        match call(pods.get_opt(name)).await {
            Ok(Some(pod)) => {
                if let Some(port) = pod_port(&wanted, &pod) {
                    chosen.push(ForwardPod {
                        name: name.clone(),
                        port,
                    });
                }
            }
            // Gone since the slices were read: not a pod to forward to.
            Ok(None) => {}
            Err(error) => return Err(describe(&error, shown)),
        }
    }
    if chosen.is_empty() && !ready.is_empty() {
        return Err(failure(
            shown,
            format!(
                "service {} sends port {remote_port} to the container port named {port_name:?}, \
                 and none of its ready pods ({}) has a container port of that name",
                target.name,
                ready.join(", ")
            ),
        ));
    }
    Ok(chosen)
}

/// The ready pods behind `target`, sorted by name, each with the port to connect to.
pub(super) fn forward_pods(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
    remote_port: u16,
) -> BoxFuture<Result<Vec<ForwardPod>, QueryError>> {
    Box::pin(pods_behind(cache, target.clone(), remote_port))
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
    use kubecortex_kube::k8s_openapi::serde_json::{self, json};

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

    fn service(value: serde_json::Value) -> Service {
        serde_json::from_value(value).expect("service")
    }

    // provenance for the four tests below: derived from the Kubernetes API reference, ServicePort
    // v1 (`port`; `targetPort` "Number or name of the port to access on the pods ... If this is a
    // string, it will be looked up as a named port in the target Pod's container ports. If this is
    // not specified, the value of the 'port' field is used (an identity map)"; `protocol`
    // defaults to TCP) and ContainerPort v1 (`name`, `containerPort`)
    // (https://kubernetes.io/docs/reference/kubernetes-api/service-resources/service-v1/
    // #ServiceSpec, page not re-read offline; checked against the k8s-openapi 0.28.0 doc
    // comments). The mapping 80 -> 8080 is the common one the mock's svc/checkout-api uses.
    fn checkout() -> Service {
        service(
            json!({"metadata": {"name": "checkout-api"}, "spec": {"ports": [
                {"name": "http", "port": 80, "targetPort": 8080},
                {"name": "metrics", "port": 9100, "targetPort": "prom"},
                {"name": "plain", "port": 8000},
                {"name": "dns", "port": 53, "protocol": "UDP", "targetPort": 5353}
            ]}}),
        )
    }

    #[test]
    fn an_integer_target_port_replaces_the_service_port() {
        let wanted = target_port(&checkout(), 80);
        assert_eq!(wanted, Ok(TargetPort::Number(8080)));
        // The same in every pod, whatever the pod says.
        assert_eq!(
            pod_port(&TargetPort::Number(8080), &pod(json!({}))),
            Some(8080)
        );
    }

    #[test]
    fn a_missing_target_port_is_the_service_port() {
        assert_eq!(target_port(&checkout(), 8000), Ok(TargetPort::Number(8000)));
    }

    #[test]
    fn a_named_target_port_is_looked_up_in_each_pod() {
        assert_eq!(
            target_port(&checkout(), 9100),
            Ok(TargetPort::Named("prom".to_owned()))
        );
        let wanted = TargetPort::Named("prom".to_owned());
        let a = pod(json!({"spec": {"containers": [
            {"name": "app", "ports": [{"name": "http", "containerPort": 8080}]},
            {"name": "sidecar", "ports": [{"name": "prom", "containerPort": 9102}]}
        ]}}));
        let b = pod(json!({"spec": {"containers": [
            {"name": "app", "ports": [{"name": "prom", "containerPort": 9300}]}
        ]}}));
        let none = pod(json!({"spec": {"containers": [
            {"name": "app", "ports": [{"name": "http", "containerPort": 8080}]},
            {"name": "bare"}
        ]}}));
        let udp = pod(json!({"spec": {"containers": [
            {"name": "app", "ports": [{"name": "prom", "containerPort": 9300, "protocol": "UDP"}]}
        ]}}));
        // A named port can differ between pods; a pod without it (or only over UDP) has none.
        assert_eq!(pod_port(&wanted, &a), Some(9102));
        assert_eq!(pod_port(&wanted, &b), Some(9300));
        assert_eq!(pod_port(&wanted, &none), None);
        assert_eq!(pod_port(&wanted, &udp), None);
        assert_eq!(pod_port(&wanted, &pod(json!({}))), None);
    }

    #[test]
    fn a_port_the_service_does_not_have_is_an_error_naming_its_ports() {
        let error = target_port(&checkout(), 8080).unwrap_err();
        // A Service port that is not there never works on a retry: it is `Unsupported`.
        assert_eq!(error.kind(), QueryErrorKind::Unsupported);
        assert_eq!(
            error.message(),
            "service checkout-api has no TCP port 8080; its ports are: 80/TCP (http), \
             9100/TCP (metrics), 8000/TCP (plain), 53/UDP (dns)"
        );
        // 53 exists only over UDP, which cannot be forwarded.
        assert!(target_port(&checkout(), 53).is_err());
        let bare = service(json!({"metadata": {"name": "x"}}));
        assert_eq!(
            target_port(&bare, 80).unwrap_err().message(),
            "service x has no TCP port 80; its ports are: none"
        );
        let bad = service(json!({"metadata": {"name": "x"}, "spec": {"ports": [
            {"port": 80, "targetPort": 0}, {"port": 81, "targetPort": 70000},
            {"port": 82, "targetPort": ""}]}}));
        for port in [80, 81, 82] {
            let error = target_port(&bad, port).unwrap_err();
            // A malformed entry is not "no such port": it stays an ordinary error.
            assert_eq!(error.kind(), QueryErrorKind::Other, "{port}");
        }
    }
}
