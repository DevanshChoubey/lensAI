//! The topology watches: six raw watches (Ingresses, Services, Deployments, `StatefulSets`,
//! `DaemonSets`, `EndpointSlices`) merged into one [`TopologyInputs`] (rules A1, A2, D7).
//!
//! The summaries KubeCortex keeps carry no labels or environment, so each kind is watched as the
//! object itself (see `raw_watch`). The merge is `crate::topology::merge_parts`; this module
//! converts objects, runs the six watches side by side and reports each merge on `sink`.
//!
//! An environment value is reduced to host and port here, in the converter, and the original
//! string is dropped; a `valueFrom` reference is never read (rule D7).

use super::convert::RowError;
use super::raw_watch::{Converted, Key, run};
use crate::backend::{BoxFuture, Repaint, Slot, WatchSink};
use crate::topology::{Merged, Parts, SliceRow, host_of_env, merge_parts};
use kubecortex_core::{
    Clock, ContextId, EnvHostRef, IngressBackend, IngressInput, IngressRule, PortRef, ReadScope,
    ResultScope, ServiceInput, Target, TopologyInputs, WorkloadInput, WorkloadKind,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use kubecortex_kube::k8s_openapi::api::core::v1::{Container, PodTemplateSpec, Service};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{
    Ingress, IngressBackend as K8sIngressBackend, ServiceBackendPort,
};
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::kube::core::NamespaceResourceScope;
use kubecortex_kube::kube::{Api, Resource};
use std::fmt::Debug;
use std::sync::{Arc, Mutex, PoisonError};

/// The label that names the Service an `EndpointSlice` belongs to.
const SERVICE_NAME_LABEL: &str = "kubernetes.io/service-name";

/// The six slots the watches fill.
struct Slots {
    ingresses: Arc<Slot<IngressInput>>,
    services: Arc<Slot<ServiceInput>>,
    deployments: Arc<Slot<WorkloadInput>>,
    stateful_sets: Arc<Slot<WorkloadInput>>,
    daemon_sets: Arc<Slot<WorkloadInput>>,
    slices: Arc<Slot<SliceRow>>,
}

impl Slots {
    fn parts(&self) -> Parts {
        Parts {
            ingresses: self.ingresses.latest(),
            services: self.services.latest(),
            deployments: self.deployments.latest(),
            stateful_sets: self.stateful_sets.latest(),
            daemon_sets: self.daemon_sets.latest(),
            slices: self.slices.latest(),
        }
    }
}

/// Runs the six watches until the future is dropped (which drops every connection, rule D4).
/// Nothing is reported until all six have answered once.
pub(super) fn watch_topology_inputs(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    context: ContextId,
    scope: ReadScope,
    sink: WatchSink<TopologyInputs>,
) -> BoxFuture {
    Box::pin(async move {
        let slots = Arc::new(Slots {
            ingresses: Slot::new(),
            services: Slot::new(),
            deployments: Slot::new(),
            stateful_sets: Slot::new(),
            daemon_sets: Slot::new(),
            slices: Slot::new(),
        });
        let merge_lock = Arc::new(Mutex::new(()));
        let repaint: Repaint = {
            let slots = Arc::clone(&slots);
            Arc::new(move || {
                let _held = merge_lock.lock().unwrap_or_else(PoisonError::into_inner);
                report(&merge_parts(&slots.parts()), &sink);
            })
        };
        let (c, s) = (&cache, &scope);
        futures::join!(
            watch(
                c,
                &context,
                s,
                "Ingress",
                convert_ingress,
                inner_sink(&slots.ingresses, &clock, &repaint)
            ),
            watch(
                c,
                &context,
                s,
                "Service",
                convert_service,
                inner_sink(&slots.services, &clock, &repaint)
            ),
            watch(
                c,
                &context,
                s,
                "Deployment",
                convert_deployment,
                inner_sink(&slots.deployments, &clock, &repaint)
            ),
            watch(
                c,
                &context,
                s,
                "StatefulSet",
                convert_stateful_set,
                inner_sink(&slots.stateful_sets, &clock, &repaint)
            ),
            watch(
                c,
                &context,
                s,
                "DaemonSet",
                convert_daemon_set,
                inner_sink(&slots.daemon_sets, &clock, &repaint)
            ),
            watch(
                c,
                &context,
                s,
                "EndpointSlice",
                convert_slice,
                inner_sink(&slots.slices, &clock, &repaint)
            ),
        );
    })
}

fn inner_sink<T>(slot: &Arc<Slot<T>>, clock: &Arc<dyn Clock>, repaint: &Repaint) -> WatchSink<T> {
    WatchSink::new(Arc::clone(slot), Arc::clone(clock), Arc::clone(repaint))
}

/// Reports one merge on `sink`: while a watch is still connecting, an inputs value that names
/// the kinds not yet answered (`pending`) and says so in its scope; otherwise the merged inputs
/// (partial when a kind is unreadable, stale when a readable watch dropped), or the failure.
fn report(merged: &Merged, sink: &WatchSink<TopologyInputs>) {
    match merged {
        Merged::Pending { waiting } => {
            let (inputs, scope) = connecting(waiting);
            sink.rows(vec![inputs], scope);
        }
        Merged::Inputs {
            inputs,
            missing,
            stale,
        } => {
            let scope = if missing.is_empty() {
                ResultScope::Complete
            } else {
                ResultScope::Partial {
                    missing: missing.clone(),
                }
            };
            sink.rows(vec![(**inputs).clone()], scope);
            if *stale {
                sink.dropped();
            }
        }
        Merged::Failed(error) => sink.failed(error.clone()),
    }
}

/// The value reported while `waiting` kinds have not answered: inputs that hold nothing but the
/// names (`pending`), and a partial scope saying each is still connecting.
fn connecting(waiting: &[&'static str]) -> (TopologyInputs, ResultScope) {
    let inputs = TopologyInputs {
        pending: waiting.iter().map(|k| (*k).to_owned()).collect(),
        ..TopologyInputs::default()
    };
    let missing = waiting
        .iter()
        .map(|k| format!("{k}: still connecting"))
        .collect();
    (inputs, ResultScope::Partial { missing })
}

/// One namespaced watch of kind `kind`, over `scope`.
async fn watch<K, T>(
    cache: &ClientCache,
    context: &ContextId,
    scope: &ReadScope,
    kind: &str,
    convert: fn(&K) -> Converted<T>,
    sink: WatchSink<T>,
) where
    K: Resource<DynamicType = (), Scope = NamespaceResourceScope>
        + Clone
        + DeserializeOwned
        + Debug
        + Send
        + 'static,
    T: Clone + Send + Sync + 'static,
{
    let namespace = match scope {
        ReadScope::All => None,
        ReadScope::One(ns) => Some(ns.clone()),
    };
    let target = Target {
        context: context.clone(),
        namespace: namespace.clone(),
        kind: kind.to_owned(),
        name: None,
    };
    let client = match cache.get(&context.0).await {
        Ok(client) => client,
        Err(message) => {
            sink.failed(super::classify::query_error(&target, &message));
            return;
        }
    };
    let api: Api<K> = match namespace {
        Some(ns) => Api::namespaced(client, &ns),
        None => Api::all(client),
    };
    run(api, convert, target, sink).await;
}

fn key(namespace: Option<&String>, name: Option<&String>) -> (Key, String) {
    let namespace = namespace.cloned().unwrap_or_default();
    let name = name.cloned().unwrap_or_default();
    (
        (namespace.clone(), name.clone()),
        format!("{namespace}/{name}"),
    )
}

fn row_error(kind: &'static str, name: String, problem: String) -> RowError {
    RowError {
        kind,
        name,
        problem,
    }
}

fn port_number(n: i32, what: &str) -> Result<u16, String> {
    u16::try_from(n).map_err(|_| format!("{what} {n} is not a port number"))
}

fn backend(b: &K8sIngressBackend) -> Result<Option<IngressBackend>, String> {
    if let Some(service) = &b.service {
        let port = match &service.port {
            Some(ServiceBackendPort {
                number: Some(n), ..
            }) => Some(PortRef::Number(port_number(*n, "backend port")?)),
            Some(ServiceBackendPort {
                name: Some(name), ..
            }) => Some(PortRef::Name(name.clone())),
            // No port, or one that names neither a number nor a name.
            Some(_) | None => None,
        };
        return Ok(Some(IngressBackend::Service {
            name: service.name.clone(),
            port,
        }));
    }
    Ok(b.resource.as_ref().map(|_| IngressBackend::Resource))
}

/// An Ingress's key and input. A rule path with neither a Service nor a resource backend (not
/// valid in `networking.k8s.io/v1`) is left out rather than drawn as something it is not.
pub(super) fn convert_ingress(ingress: &Ingress) -> Converted<IngressInput> {
    let (k, label) = key(
        ingress.metadata.namespace.as_ref(),
        ingress.metadata.name.as_ref(),
    );
    let input = ingress_input(ingress).map_err(|p| row_error("Ingress", label, p));
    (k, input)
}

fn ingress_input(ingress: &Ingress) -> Result<IngressInput, String> {
    let spec = ingress.spec.as_ref();
    let mut rules = Vec::new();
    for rule in spec.and_then(|s| s.rules.as_ref()).into_iter().flatten() {
        let paths = rule.http.iter().flat_map(|http| http.paths.iter());
        for path in paths {
            if let Some(b) = backend(&path.backend)? {
                rules.push(IngressRule {
                    host: rule.host.clone(),
                    path: path.path.clone().unwrap_or_default(),
                    backend: b,
                });
            }
        }
    }
    let default_backend = match spec.and_then(|s| s.default_backend.as_ref()) {
        Some(b) => backend(b)?,
        None => None,
    };
    Ok(IngressInput {
        namespace: ingress.metadata.namespace.clone().unwrap_or_default(),
        name: ingress.metadata.name.clone().unwrap_or_default(),
        rules,
        default_backend,
    })
}

/// A Service's key and input: its selector and the port numbers it exposes.
pub(super) fn convert_service(service: &Service) -> Converted<ServiceInput> {
    let (k, label) = key(
        service.metadata.namespace.as_ref(),
        service.metadata.name.as_ref(),
    );
    let input = service_input(service).map_err(|p| row_error("Service", label, p));
    (k, input)
}

fn service_input(service: &Service) -> Result<ServiceInput, String> {
    let spec = service.spec.as_ref();
    let mut ports = Vec::new();
    for port in spec.and_then(|s| s.ports.as_ref()).into_iter().flatten() {
        ports.push(port_number(port.port, "service port")?);
    }
    Ok(ServiceInput {
        namespace: service.metadata.namespace.clone().unwrap_or_default(),
        name: service.metadata.name.clone().unwrap_or_default(),
        selector: spec.and_then(|s| s.selector.clone()).unwrap_or_default(),
        ports,
    })
}

/// The hosts the plain environment values of `containers` name, sorted and without repeats. A
/// `valueFrom` reference is skipped unread, and so is a value that is not a host.
fn env_hosts(containers: &[Container]) -> Vec<EnvHostRef> {
    let mut hosts: Vec<EnvHostRef> = containers
        .iter()
        .flat_map(|c| c.env.iter().flatten())
        .filter(|var| var.value_from.is_none())
        .filter_map(|var| host_of_env(&var.name, var.value.as_deref()?))
        .collect();
    hosts.sort_by(|a, b| (&a.var, &a.host, a.port).cmp(&(&b.var, &b.host, b.port)));
    hosts.dedup();
    hosts
}

fn count(n: Option<i32>, what: &str) -> Result<u32, String> {
    // The API omits a zero count, so an absent status count is 0.
    let n = n.unwrap_or(0);
    u32::try_from(n).map_err(|_| format!("{what} {n} is negative"))
}

fn workload(
    kind: WorkloadKind,
    meta: &kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
    template: Option<&PodTemplateSpec>,
    (desired, ready): (u32, u32),
) -> WorkloadInput {
    let containers = template
        .and_then(|t| t.spec.as_ref())
        .map_or(&[][..], |spec| spec.containers.as_slice());
    WorkloadInput {
        kind,
        namespace: meta.namespace.clone().unwrap_or_default(),
        name: meta.name.clone().unwrap_or_default(),
        pod_labels: template
            .and_then(|t| t.metadata.as_ref())
            .and_then(|m| m.labels.clone())
            .unwrap_or_default(),
        env_hosts: env_hosts(containers),
        desired,
        ready,
    }
}

/// A Deployment's key and input. `spec.replicas` defaults to 1 when absent (the API default).
pub(super) fn convert_deployment(d: &Deployment) -> Converted<WorkloadInput> {
    let (k, label) = key(d.metadata.namespace.as_ref(), d.metadata.name.as_ref());
    let counts = count(
        d.spec.as_ref().and_then(|s| s.replicas).or(Some(1)),
        "replicas",
    )
    .and_then(|desired| {
        let ready = count(
            d.status.as_ref().and_then(|s| s.ready_replicas),
            "ready replicas",
        )?;
        Ok((desired, ready))
    });
    let input = counts
        .map(|c| {
            workload(
                WorkloadKind::Deployment,
                &d.metadata,
                d.spec.as_ref().map(|s| &s.template),
                c,
            )
        })
        .map_err(|p| row_error("Deployment", label, p));
    (k, input)
}

/// A `StatefulSet`'s key and input. `spec.replicas` defaults to 1 when absent.
pub(super) fn convert_stateful_set(s: &StatefulSet) -> Converted<WorkloadInput> {
    let (k, label) = key(s.metadata.namespace.as_ref(), s.metadata.name.as_ref());
    let counts = count(
        s.spec.as_ref().and_then(|x| x.replicas).or(Some(1)),
        "replicas",
    )
    .and_then(|desired| {
        let ready = count(
            s.status.as_ref().and_then(|x| x.ready_replicas),
            "ready replicas",
        )?;
        Ok((desired, ready))
    });
    let input = counts
        .map(|c| {
            workload(
                WorkloadKind::StatefulSet,
                &s.metadata,
                s.spec.as_ref().map(|x| &x.template),
                c,
            )
        })
        .map_err(|p| row_error("StatefulSet", label, p));
    (k, input)
}

/// A `DaemonSet`'s key and input: desired is the number of nodes it should run on.
pub(super) fn convert_daemon_set(d: &DaemonSet) -> Converted<WorkloadInput> {
    let (k, label) = key(d.metadata.namespace.as_ref(), d.metadata.name.as_ref());
    let counts = count(
        d.status.as_ref().map(|s| s.desired_number_scheduled),
        "desired number scheduled",
    )
    .and_then(|desired| {
        let ready = count(d.status.as_ref().map(|s| s.number_ready), "number ready")?;
        Ok((desired, ready))
    });
    let input = counts
        .map(|c| {
            workload(
                WorkloadKind::DaemonSet,
                &d.metadata,
                d.spec.as_ref().map(|s| &s.template),
                c,
            )
        })
        .map_err(|p| row_error("DaemonSet", label, p));
    (k, input)
}

/// An `EndpointSlice`'s key and counts. An endpoint whose `ready` condition is absent counts as
/// ready (the API says a nil value is to be read as true).
pub(super) fn convert_slice(slice: &EndpointSlice) -> Converted<SliceRow> {
    let (k, _) = key(
        slice.metadata.namespace.as_ref(),
        slice.metadata.name.as_ref(),
    );
    let ready = slice
        .endpoints
        .iter()
        .filter(|e| e.conditions.as_ref().and_then(|c| c.ready).unwrap_or(true))
        .count();
    let row = SliceRow {
        namespace: slice.metadata.namespace.clone().unwrap_or_default(),
        service: slice
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(SERVICE_NAME_LABEL))
            .cloned(),
        ready: u32::try_from(ready).unwrap_or(u32::MAX),
        total: u32::try_from(slice.endpoints.len()).unwrap_or(u32::MAX),
    };
    (k, Ok(row))
}

#[cfg(test)]
mod tests {
    use super::connecting;
    use kubecortex_core::ResultScope;

    #[test]
    fn a_connecting_report_names_the_kinds_not_yet_answered() {
        // derived from rule A1 and the `watch_topology_inputs` doc ("`Partial { missing }` naming
        // each kind that is ... still connecting"): the inputs carry only the names, nothing else.
        let (inputs, scope) = connecting(&["Ingress", "EndpointSlice"]);
        assert_eq!(inputs.pending, ["Ingress", "EndpointSlice"]);
        assert!(inputs.ingresses.is_empty() && inputs.services.is_empty());
        assert!(inputs.workloads.is_empty() && inputs.endpoints.is_empty());
        assert_eq!(inputs.missing, []);
        assert_eq!(
            scope,
            ResultScope::Partial {
                missing: vec![
                    "Ingress: still connecting".to_owned(),
                    "EndpointSlice: still connecting".to_owned()
                ]
            }
        );
    }
}
