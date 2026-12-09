//! The reads behind the Path tab (Wave 38, IR-9): the Service, its `EndpointSlices` and pods, the
//! namespace's `NetworkPolicies`, the policy kinds the cluster serves that the app does not read, the
//! Ingress, and a named sender's pods. Each read is a value or the reason it failed (rule A1); one
//! failing read never hides the others. Nothing is sent to any pod or host.

use super::kube_error::{CallError, call};
use super::net_read::served_versions;
use super::path_parse as parse;
use super::reads::read_value;
use super::references::pages;
use crate::backend::BoxFuture;
use crate::path::{
    OtherPolicyKind, PathInputs, PodFacts, Read, Sender, SenderPods, Start, peer_sources,
    resolve_peer_key,
};
use kubecortex_core::{
    ContextId, ObjectRef, PathSource, QueryError, QueryErrorKind, QueryResult, ResourceKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::{Namespace, Pod, Service};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// The policy kinds the app does not read, as a closed list of `(group, plural, kind)`.
/// Provenance, read 2026-12-10:
/// - `observed`: `AdminNetworkPolicy` and `BaselineAdminNetworkPolicy` in group
///   `policy.networking.k8s.io` (network-policy-api.sigs.k8s.io lists both, with version `v1alpha1`
///   in its link anchors, and now lists `ClusterNetworkPolicy` as their successor, which is not in
///   this list); `AuthorizationPolicy` in `security.istio.io/v1`
///   (istio.io/latest/docs/reference/config/security/authorization-policy/); the kind names
///   `CiliumNetworkPolicy` and `CiliumClusterwideNetworkPolicy` (docs.cilium.io policy pages).
/// - `pending`: the `cilium.io` group string (the pages read name the kinds, not the group); Calico's
///   `crd.projectcalico.org` group (docs.tigera.io shows `projectcalico.org/v3` for the API, not the
///   CRD group the Kubernetes datastore stores them in); every plural resource name.
const OTHER_POLICY_KINDS: [(&str, &str, &str); 7] = [
    ("cilium.io", "ciliumnetworkpolicies", "CiliumNetworkPolicy"),
    (
        "cilium.io",
        "ciliumclusterwidenetworkpolicies",
        "CiliumClusterwideNetworkPolicy",
    ),
    ("crd.projectcalico.org", "networkpolicies", "NetworkPolicy"),
    (
        "crd.projectcalico.org",
        "globalnetworkpolicies",
        "GlobalNetworkPolicy",
    ),
    (
        "policy.networking.k8s.io",
        "adminnetworkpolicies",
        "AdminNetworkPolicy",
    ),
    (
        "policy.networking.k8s.io",
        "baselineadminnetworkpolicies",
        "BaselineAdminNetworkPolicy",
    ),
    (
        "security.istio.io",
        "authorizationpolicies",
        "AuthorizationPolicy",
    ),
];

/// The groups of [`OTHER_POLICY_KINDS`], each once.
fn groups() -> Vec<&'static str> {
    let mut g: Vec<&str> = OTHER_POLICY_KINDS.iter().map(|(g, _, _)| *g).collect();
    g.dedup();
    g
}

fn unread(error: &CallError, kind: &str, subject: &ObjectRef) -> String {
    let target = Target {
        context: subject.context.clone(),
        namespace: subject.namespace.clone(),
        kind: kind.to_owned(),
        name: None,
    };
    error.to_query_error(&target).message
}

async fn other_kinds(client: &Client, subject: &ObjectRef) -> Read<Vec<OtherPolicyKind>> {
    let mut found = Vec::new();
    for group in groups() {
        match served_versions(client, group).await {
            Ok(served) => {
                for (g, plural, kind) in OTHER_POLICY_KINDS {
                    if g == group && served.contains_key(plural) {
                        found.push(OtherPolicyKind {
                            kind: kind.to_owned(),
                            group: g.to_owned(),
                        });
                    }
                }
            }
            Err(e) => return Read::Unread(unread(&e, "API groups", subject)),
        }
    }
    Read::Value(found)
}

async fn sender_pods(
    client: &Client,
    subject: &ObjectRef,
    (namespace, labels): (String, crate::path::Labels),
) -> Sender {
    let selector = labels
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",");
    let api: Api<Pod> = Api::namespaced(client.clone(), &namespace);
    let pods = match call(api.list(&ListParams::default().labels(&selector))).await {
        Ok(list) => list,
        Err(e) => {
            return Sender::Unknown(format!(
                "the sending pods could not be read ({})",
                unread(&e, "Pod", subject)
            ));
        }
    };
    if pods.items.is_empty() {
        return Sender::Unknown(format!(
            "no pod in {namespace} carries the labels {selector}"
        ));
    }
    let ns_api: Api<Namespace> = Api::all(client.clone());
    let namespace_labels = call(ns_api.get_opt(&namespace))
        .await
        .ok()
        .flatten()
        .map(|n| parse::labels_of(n.metadata.labels));
    Sender::Pods(SenderPods {
        label: format!("pods {selector} in {namespace}"),
        namespace,
        namespace_labels,
        pods: pods
            .items
            .iter()
            .map(|p| p.metadata.labels.clone().unwrap_or_default())
            .collect(),
    })
}

fn failed(subject: &ObjectRef, message: String) -> QueryResult<PathInputs> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Other,
        target: Target {
            context: subject.context.clone(),
            namespace: subject.namespace.clone(),
            kind: subject.kind.as_str().to_owned(),
            name: Some(subject.name.clone()),
        },
        message,
    })
}

/// The path inputs for a Service or an Ingress.
pub(super) fn path_inputs(
    cache: Arc<ClientCache>,
    context: ContextId,
    subject: ObjectRef,
    source: Option<String>,
) -> BoxFuture<QueryResult<PathInputs>> {
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(why) => return failed(&subject, why),
        };
        let Some(namespace) = subject.namespace.clone() else {
            return failed(&subject, "the object has no namespace".to_owned());
        };
        // Which Service, and where the path starts.
        let ingresses: Api<Ingress> = Api::namespaced(client.clone(), &namespace);
        let (service_name, start, ingress_sources) = if subject.kind == ResourceKind::Ingress {
            match call(ingresses.get_opt(&subject.name)).await {
                Ok(Some(i)) => {
                    let facts = parse::ingress(&i, None);
                    let name = match &facts.backend {
                        Some(crate::path::IngressBackend::Service { name, .. }) => name.clone(),
                        Some(crate::path::IngressBackend::Resource(_)) | None => String::new(),
                    };
                    (name, Start::Ingress(facts), Vec::new())
                }
                Ok(None) => return failed(&subject, "the Ingress no longer exists".to_owned()),
                Err(e) => return failed(&subject, unread(&e, "Ingress", &subject)),
            }
        } else if subject.kind == ResourceKind::Service {
            let (start, sources) = service_start(&ingresses, &subject, source.as_deref()).await;
            (subject.name.clone(), start, sources)
        } else {
            return QueryResult::Unsupported {
                reason: format!("{} has no Path tab", subject.kind.as_str()),
            };
        };
        let svc_api: Api<Service> = Api::namespaced(client.clone(), &namespace);
        let service = if service_name.is_empty() {
            Read::Value(None)
        } else {
            match call(svc_api.get_opt(&service_name)).await {
                Ok(s) => Read::Value(s.as_ref().map(parse::service)),
                Err(e) => Read::Unread(unread(&e, "Service", &subject)),
            }
        };
        let slices_api: Api<EndpointSlice> = Api::namespaced(client.clone(), &namespace);
        let selector_text = format!("kubernetes.io/service-name={service_name}");
        let slices =
            match call(slices_api.list(&ListParams::default().labels(&selector_text))).await {
                Ok(l) => Read::Value(l.items.iter().map(parse::slice).collect()),
                Err(e) => Read::Unread(unread(&e, "EndpointSlice", &subject)),
            };
        let pods = pods_of(&client, &namespace, &service, &subject).await;
        let policies = policies_of(&client, &namespace, &subject).await;
        let other = other_kinds(&client, &subject).await;
        let mut sources = ingress_sources;
        if let Read::Value(p) = &policies {
            sources.extend(peer_sources(p, &namespace));
        }
        let sender = sender_for(&client, &subject, &start, source.as_deref()).await;
        let chosen = source
            .as_deref()
            .and_then(|k| sources.iter().find(|s| s.key == k).cloned());
        read_value(PathInputs {
            subject,
            start,
            service_name,
            service,
            slices,
            pods,
            policies,
            other_policy_kinds: other,
            sender,
            source: chosen,
            sources,
            read_at: UNIX_EPOCH,
        })
    })
}

async fn service_start(
    ingresses: &Api<Ingress>,
    subject: &ObjectRef,
    source: Option<&str>,
) -> (Start, Vec<PathSource>) {
    let list = match call(ingresses.list(&ListParams::default())).await {
        Ok(l) => l.items,
        Err(_) => Vec::new(),
    };
    let named: Vec<&Ingress> = list
        .iter()
        .filter(|i| parse::ingress_names(i, &subject.name))
        .collect();
    let mut sources: Vec<PathSource> = named
        .iter()
        .map(|i| {
            let name = i.metadata.name.clone().unwrap_or_default();
            PathSource {
                label: format!("From Ingress {name}"),
                key: format!("ingress|{name}"),
            }
        })
        .collect();
    sources.sort_by(|a, b| a.key.cmp(&b.key));
    let start = source
        .and_then(|k| k.strip_prefix("ingress|"))
        .and_then(|name| {
            named
                .iter()
                .find(|i| i.metadata.name.as_deref() == Some(name))
        })
        .map_or(Start::Service, |i| {
            Start::Ingress(parse::ingress(i, Some(&subject.name)))
        });
    (start, sources)
}

async fn sender_for(
    client: &Client,
    subject: &ObjectRef,
    start: &Start,
    source: Option<&str>,
) -> Sender {
    match start {
        Start::Ingress(_) => {
            Sender::Unknown("which pods are the ingress controller is not known".to_owned())
        }
        Start::Route(_) => {
            Sender::Unknown("which pods carry Gateway traffic is not known".to_owned())
        }
        Start::Service => match source.and_then(resolve_peer_key) {
            Some(key) => sender_pods(client, subject, key).await,
            None => Sender::None,
        },
    }
}

async fn pods_of(
    client: &Client,
    namespace: &str,
    service: &Read<Option<crate::path::ServiceFacts>>,
    subject: &ObjectRef,
) -> Read<Vec<PodFacts>> {
    let Read::Value(Some(s)) = service else {
        return Read::Value(Vec::new());
    };
    if s.selector.is_empty() {
        return Read::Value(Vec::new());
    }
    let selector = s
        .selector
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",");
    let api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    match pages_labelled(&api, &selector).await {
        Ok(items) => Read::Value(items.iter().map(parse::pod).collect()),
        Err(e) => Read::Unread(unread(&e, "Pod", subject)),
    }
}

async fn pages_labelled(api: &Api<Pod>, selector: &str) -> Result<Vec<Pod>, CallError> {
    call(api.list(&ListParams::default().labels(selector)))
        .await
        .map(|l| l.items)
}

async fn policies_of(
    client: &Client,
    namespace: &str,
    subject: &ObjectRef,
) -> Read<Vec<crate::path::PolicyFacts>> {
    let api: Api<NetworkPolicy> = Api::namespaced(client.clone(), namespace);
    match pages(api).await {
        Ok(items) => {
            let mut out = Vec::new();
            for p in &items {
                match parse::policy(p) {
                    Ok(f) => out.push(f),
                    Err(why) => return Read::Unread(why),
                }
            }
            Read::Value(out)
        }
        Err(e) => Read::Unread(unread(&e, "NetworkPolicy", subject)),
    }
}

/// One GET of `/` through the service proxy: a `Status` from the API server is an error (403 is
/// `Forbidden`, 401 `AuthExpired`); what the Service answers is a value.
pub(super) fn service_proxy(
    cache: Arc<ClientCache>,
    service: ObjectRef,
    port: String,
) -> BoxFuture<QueryResult<crate::live::ProxyAnswer>> {
    use kubecortex_kube::service_proxy::{ProxyReply, get_root};
    Box::pin(async move {
        let target = Target {
            context: service.context.clone(),
            namespace: service.namespace.clone(),
            kind: "Service proxy".to_owned(),
            name: Some(service.name.clone()),
        };
        let client = match cache.get(&service.context.0).await {
            Ok(c) => c,
            Err(why) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target,
                    message: why,
                });
            }
        };
        let Some(namespace) = service.namespace.as_deref() else {
            return QueryResult::Unsupported {
                reason: "the Service has no namespace".to_owned(),
            };
        };
        let started = std::time::Instant::now();
        match get_root(&client, namespace, &service.name, &port).await {
            Ok(ProxyReply::Answer { status }) => read_value(crate::live::ProxyAnswer {
                status,
                took_millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            }),
            Ok(ProxyReply::ApiStatus { code, message }) => QueryResult::Error(QueryError {
                kind: super::kube_error::kind_for_status(code),
                target,
                message,
            }),
            Err(e) => QueryResult::Error(QueryError {
                kind: QueryErrorKind::ConnectionFailed,
                target,
                message: e.to_string(),
            }),
        }
    })
}
