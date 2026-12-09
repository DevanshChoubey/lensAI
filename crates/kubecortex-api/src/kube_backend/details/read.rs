//! The reads behind a pane's details. A secondary read that fails is passed on as its reason, so
//! the pane says what is missing (rule A1). A Secret is read as metadata only (rule D7).

use super::{PodsRead, Related, USERS, Usage, UsersRead, build, custom, items, obj, str_of};
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::kube_backend::classify::query_error;
use crate::kube_backend::cluster_info::NO_METRICS;
use crate::kube_backend::kinds::common::selector_terms;
use crate::kube_backend::kinds::failure_reason;
use crate::kube_backend::kube_error::{CallError, call};
use crate::kube_backend::reads::{dynamic_api, read_scoped};
use crate::kube_backend::references;
use futures::StreamExt;
use futures::future::join_all;
use futures::stream;
use kubecortex_core::{
    DetailsTarget, ObjectDetails, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    ResultScope, parse_bytes, parse_cpu_millis,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::ReplicaSet;
use kubecortex_kube::k8s_openapi::api::core::v1::{Namespace, Pod, Secret};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRole, Role};
use kubecortex_kube::k8s_openapi::serde_json::{self, Value, json};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::{ApiResource, DynamicObject, GroupVersionKind, Request};
use kubecortex_kube::kube::{Api, Client};
use std::sync::Arc;

/// How many namespaces are read at once, and at most, when a node's pods cannot be listed in one
/// go.
const AT_ONCE: usize = 8;
const MOST_NAMESPACES: usize = 200;

/// An object in full.
pub(in crate::kube_backend) fn object_details(
    cache: Arc<ClientCache>,
    of: &DetailsTarget,
) -> BoxFuture<QueryResult<ObjectDetails>> {
    let of = of.clone();
    Box::pin(async move {
        let of = match of {
            DetailsTarget::Object(of) => of,
            DetailsTarget::Custom(of) => {
                return match cache.get(&of.context.0).await {
                    Ok(client) => custom::read(client, &of).await,
                    Err(why) => QueryResult::Error(query_error(&custom::target(&of), &why)),
                };
            }
        };
        let shown = target_of(&of);
        let client = match cache.get(&of.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let object = match object(&client, &of).await {
            Ok(object) => object,
            Err(error) => return QueryResult::Error(*error),
        };
        let related = related(&client, &of, &object).await;
        let (mut details, missing) = build(&of, &object, &related);
        // References come after the object's own facts (Wave 37).
        let mut at = usize::from(!details.sections.is_empty());
        if let Some(refs) = references::pane_section(&client, &of, &object).await {
            details.sections.insert(at, refs);
            at += 1;
        }
        // Then what the cluster keeps of its past.
        if let Some(past) = super::history::pane_section(&client, &of, &object).await {
            details
                .sections
                .insert(at.min(details.sections.len()), past);
        }
        let scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        read_scoped(details, scope)
    })
}

async fn object(client: &Client, of: &ObjectRef) -> Result<Value, Box<QueryError>> {
    let shown = target_of(of);
    let failed = |e: CallError| Box::new(e.to_query_error(&shown));
    let written = if of.kind == ResourceKind::Secret {
        let Some(namespace) = &of.namespace else {
            return Err(Box::new(query_error(&shown, "a secret needs a namespace")));
        };
        let api: Api<Secret> = Api::namespaced(client.clone(), namespace);
        let found = call(api.get_metadata(&of.name)).await.map_err(failed)?;
        serde_json::to_value(found.metadata).map(|metadata| json!({ "metadata": metadata }))
    } else {
        let api = dynamic_api(client.clone(), of)?;
        serde_json::to_value(call(api.get(&of.name)).await.map_err(failed)?)
    };
    written.map_err(|_| {
        Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of(of),
            message: "the object could not be read as JSON".to_owned(),
        })
    })
}

/// How many objects one answer of a list may hold.
const PAGE: u32 = 500;

/// Lists a kind, in one namespace or all, to its last page.
pub(super) async fn list(
    client: &Client,
    resource: ApiResource,
    namespace: Option<&str>,
    params: ListParams,
) -> Result<Vec<Value>, CallError> {
    let api: Api<DynamicObject> = match namespace {
        Some(ns) => Api::namespaced_with(client.clone(), ns, &resource),
        None => Api::all_with(client.clone(), &resource),
    };
    let mut all = Vec::new();
    let mut page = params.clone().limit(PAGE);
    loop {
        let found = match call(api.list(&page)).await {
            Ok(found) => found,
            // The list changed too much to go on from its last page: read it again, in one go.
            Err(e) if e.status_code() == Some(410) && page.continue_token.is_some() => {
                all.clear();
                call(api.list(&params)).await?
            }
            Err(e) => return Err(e),
        };
        let next = found.metadata.continue_.filter(|token| !token.is_empty());
        // Every item came from JSON a moment ago, so each one writes back.
        let items = found.items.into_iter();
        all.extend(items.filter_map(|item| serde_json::to_value(item).ok()));
        match next {
            Some(token) => page = params.clone().limit(PAGE).continue_token(&token),
            None => return Ok(all),
        }
    }
}

async fn related(client: &Client, of: &ObjectRef, object: &Value) -> Related {
    let mut related = Related::default();
    let ns = of.namespace.as_deref();
    let pods_in = |params| list(client, ApiResource::erase::<Pod>(&()), ns, params);
    match of.kind {
        ResourceKind::Node => related.pods = node_pods(client, &of.name).await,
        ResourceKind::Deployment => {
            let sets = list(
                client,
                ApiResource::erase::<ReplicaSet>(&()),
                ns,
                selector(object),
            )
            .await;
            related.others = sets
                .map(|all| owned(all, &[uid(object)]))
                .map_err(|e| failure_reason(&e));
            related.pods = match &related.others {
                Ok(sets) => {
                    let owners: Vec<String> = sets.iter().map(uid).collect();
                    pods(pods_in(selector(object)).await, |all| owned(all, &owners))
                }
                Err(why) => Err(format!("which ReplicaSets are its own is unknown, {why}")),
            };
        }
        ResourceKind::StatefulSet | ResourceKind::DaemonSet | ResourceKind::Job => {
            let owners = [uid(object)];
            related.pods = pods(pods_in(selector(object)).await, |all| owned(all, &owners));
        }
        ResourceKind::Service => {
            let label = format!("kubernetes.io/service-name={}", of.name);
            let params = ListParams::default().labels(&label);
            related.others = list(client, ApiResource::erase::<EndpointSlice>(&()), ns, params)
                .await
                .map_err(|e| failure_reason(&e));
            let wanted: Vec<String> = obj(obj(object, "spec"), "selector")
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some(format!("{k}={}", v.as_str()?)))
                .collect();
            let params = ListParams::default().labels(&wanted.join(","));
            related.pods = pods(pods_in(params).await, |all| all);
        }
        ResourceKind::PersistentVolumeClaim => {
            related.pods = pods(pods_in(ListParams::default()).await, |all| all);
        }
        ResourceKind::ConfigMap | ResourceKind::Secret => {
            related.users = users(client, ns).await;
        }
        ResourceKind::RoleBinding | ResourceKind::ClusterRoleBinding => {
            related.role = role(client, ns, obj(object, "roleRef")).await;
        }
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::CronJob
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount => {}
    }
    if related
        .pods
        .as_ref()
        .is_ok_and(|read| !read.pods.is_empty())
    {
        related.usage = usage(client, ns).await;
    }
    related
}

/// Everything that may use a Secret or a `ConfigMap` of the namespace.
async fn users(client: &Client, ns: Option<&str>) -> UsersRead {
    let reads = USERS.map(|kind| async move {
        let (group, version) = kind.api_version().split_once('/').unwrap_or(("", "v1"));
        let gvk = GroupVersionKind::gvk(group, version, kind.as_str());
        let resource = ApiResource::from_gvk(&gvk);
        (
            kind,
            list(client, resource, ns, ListParams::default()).await,
        )
    });
    let mut read = UsersRead::default();
    for (kind, found) in join_all(reads).await {
        match found {
            Ok(found) => read.objects.extend(found.into_iter().map(|o| (kind, o))),
            Err(e) => read
                .missing
                .push(format!("{}s: {}", kind.as_str(), failure_reason(&e))),
        }
    }
    read
}

fn pods(
    read: Result<Vec<Value>, CallError>,
    keep: impl FnOnce(Vec<Value>) -> Vec<Value>,
) -> Result<PodsRead, String> {
    read.map(|all| PodsRead {
        pods: keep(all),
        missing: Vec::new(),
    })
    .map_err(|e| failure_reason(&e))
}

/// The object's own selector, to ask the server for less. Who owns what is decided by uid after,
/// so a selector this version cannot read only means a longer list.
pub(super) fn selector(object: &Value) -> ListParams {
    let written = obj(obj(object, "spec"), "selector").clone();
    let terms = serde_json::from_value(written).map(|s| selector_terms(&s));
    match terms {
        Ok(Ok(terms)) => ListParams::default().labels(&terms.join(",")),
        Ok(Err(_)) | Err(_) => ListParams::default(),
    }
}

pub(super) fn uid(object: &Value) -> String {
    str_of(obj(object, "metadata"), "uid")
        .unwrap_or_default()
        .to_owned()
}

/// The objects whose controller is one of `owners`.
pub(super) fn owned(mut all: Vec<Value>, owners: &[String]) -> Vec<Value> {
    all.retain(|o| {
        items(obj(o, "metadata"), "ownerReferences")
            .iter()
            .any(|r| {
                r.get("controller").and_then(Value::as_bool) == Some(true)
                    && str_of(r, "uid")
                        .is_some_and(|u| !u.is_empty() && owners.iter().any(|o| o == u))
            })
    });
    all
}

/// A node's pods. Without the right to list pods everywhere, each namespace is asked in turn, and
/// those that refuse are named.
async fn node_pods(client: &Client, node: &str) -> Result<PodsRead, String> {
    let resource = ApiResource::erase::<Pod>(&());
    let params = ListParams::default().fields(&format!("spec.nodeName={node}"));
    let why = match list(client, resource.clone(), None, params.clone()).await {
        Ok(pods) => {
            return Ok(PodsRead {
                pods,
                missing: Vec::new(),
            });
        }
        Err(e) if e.status_code() == Some(403) => failure_reason(&e),
        Err(e) => return Err(failure_reason(&e)),
    };
    let spaces = list(
        client,
        ApiResource::erase::<Namespace>(&()),
        None,
        ListParams::default(),
    )
    .await
    .map_err(|_| why)?;
    let mut names: Vec<String> = spaces
        .iter()
        .filter_map(|s| str_of(obj(s, "metadata"), "name").map(str::to_owned))
        .collect();
    names.sort();
    let mut read = PodsRead::default();
    let over = names.split_off(MOST_NAMESPACES.min(names.len()));
    if !over.is_empty() {
        read.missing
            .push(format!("{} more namespaces, not asked", over.len()));
    }
    let mut asked = stream::iter(names)
        .map(|ns| {
            let (resource, params) = (resource.clone(), params.clone());
            async move {
                let pods = list(client, resource, Some(&ns), params).await;
                (ns, pods)
            }
        })
        .buffered(AT_ONCE);
    let mut any = false;
    while let Some((ns, pods)) = asked.next().await {
        match pods {
            Ok(pods) => {
                any = true;
                read.pods.extend(pods);
            }
            Err(e) => read
                .missing
                .push(format!("namespace {ns}: {}", failure_reason(&e))),
        }
    }
    if any {
        Ok(read)
    } else {
        Err("forbidden in every namespace".to_owned())
    }
}

async fn role(client: &Client, ns: Option<&str>, of: &Value) -> Result<Value, String> {
    let name = str_of(of, "name").unwrap_or_default();
    let (resource, ns) = match (str_of(of, "kind"), ns) {
        (Some("ClusterRole"), _) => (ApiResource::erase::<ClusterRole>(&()), None),
        (Some("Role"), Some(ns)) => (ApiResource::erase::<Role>(&()), Some(ns)),
        (kind, _) => return Err(format!("{} is not a role", kind.unwrap_or("nothing"))),
    };
    let api: Api<DynamicObject> = match ns {
        Some(ns) => Api::namespaced_with(client.clone(), ns, &resource),
        None => Api::all_with(client.clone(), &resource),
    };
    let found = call(api.get(name)).await.map_err(|e| failure_reason(&e))?;
    serde_json::to_value(found).map_err(|_| "it could not be read as JSON".to_owned())
}

/// CPU and memory from metrics-server, for one namespace or all.
async fn usage(client: &Client, ns: Option<&str>) -> Result<Usage, String> {
    let path = match ns {
        Some(ns) => format!("/apis/metrics.k8s.io/v1beta1/namespaces/{ns}/pods"),
        None => "/apis/metrics.k8s.io/v1beta1/pods".to_owned(),
    };
    let request = Request::new(path)
        .list(&ListParams::default())
        .map_err(|e| format!("the metrics request could not be built: {e}"))?;
    let body = call(client.request::<Value>(request)).await.map_err(|e| {
        if e.status_code() == Some(404) {
            NO_METRICS.to_owned()
        } else {
            failure_reason(&e)
        }
    })?;
    Ok(usage_of(&body))
}

/// Each pod's containers summed. A pod with a figure that is not exact is left out: the pane then
/// says it is not reported, instead of showing too little.
pub(super) fn usage_of(body: &Value) -> Usage {
    items(body, "items")
        .iter()
        .filter_map(|pod| {
            let (mut cpu, mut memory) = (0_u64, 0_u64);
            for c in items(pod, "containers") {
                let used = obj(c, "usage");
                cpu = cpu.checked_add(parse_cpu_millis(str_of(used, "cpu")?).ok()?)?;
                memory = memory.checked_add(parse_bytes(str_of(used, "memory")?).ok()?)?;
            }
            Some((super::pods::key(pod), (cpu, memory)))
        })
        .collect()
}
