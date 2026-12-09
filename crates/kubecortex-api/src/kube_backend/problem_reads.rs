//! The reads the Problems detectors need beyond the watches (Wave 37; closes IR-3, IR-6, IR-7 and
//! IR-8). Each answers a value (partial when a kind could not be listed, naming it), `Unsupported`
//! when nothing could be read, or an error; a refused list is never an empty one (rule A1).

use super::convert::system_time;
use super::kube_error::{CallError, call};
use super::reads::read_scoped;
use super::references::{api_of, failure, pages};
use crate::backend::BoxFuture;
use crate::sre::detect::namespace_anchor;
use futures::future::join_all;
use kubecortex_core::sre::{
    BudgetState, DeletingObject, OperatorCondition, OperatorKind, PodController,
    ServiceLoadBalancer, VolumePhase, VolumeState,
};
use kubecortex_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ReadScope, ResourceKind,
    ResultScope, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::batch::v1::Job;
use kubecortex_kube::k8s_openapi::api::core::v1::{
    Namespace, PersistentVolume, PersistentVolumeClaim, Pod, Service,
};
use kubecortex_kube::k8s_openapi::api::networking::v1::Ingress;
use kubecortex_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::{ApiResource, DynamicObject, GroupVersionKind};
use kubecortex_kube::kube::{Api, Client, Resource};
use std::fmt::Debug;
use std::sync::Arc;

async fn client_for(
    cache: &ClientCache,
    context: &ContextId,
    what: &str,
) -> Result<Client, Box<QueryError>> {
    cache.get(&context.0).await.map_err(|why| {
        Box::new(QueryError {
            kind: QueryErrorKind::ConnectionFailed,
            target: Target {
                context: context.clone(),
                namespace: None,
                kind: what.to_owned(),
                name: None,
            },
            message: why,
        })
    })
}

/// A value, partial when some kinds failed; `Unsupported` when every one did.
fn gather<T>(rows: Vec<T>, failed: Vec<String>, tried: usize) -> QueryResult<Vec<T>> {
    if failed.len() == tried {
        return QueryResult::Unsupported {
            reason: format!("nothing could be listed ({})", failed.join("; ")),
        };
    }
    let mut missing = failed;
    missing.sort();
    let scope = if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    };
    read_scoped(rows, scope)
}

fn object(context: &ContextId, kind: ResourceKind, meta: &ObjectMeta) -> Option<ObjectRef> {
    Some(ObjectRef {
        context: context.clone(),
        namespace: meta.namespace.clone(),
        kind,
        name: meta.name.clone()?,
    })
}

// --- IR-6: objects being deleted ---------------------------------------------------------------

async fn deleting_of<K>(
    api: Api<K>,
    context: &ContextId,
    kind: ResourceKind,
) -> Result<Vec<DeletingObject>, CallError>
where
    K: Resource + Clone + serde::de::DeserializeOwned + Debug,
{
    let mut out = Vec::new();
    let mut params = ListParams::default().limit(500);
    loop {
        let page = call(api.list_metadata(&params)).await?;
        let next = page.metadata.continue_.filter(|t| !t.is_empty());
        for item in page.items {
            let meta = item.metadata;
            let Some(at) = meta
                .deletion_timestamp
                .as_ref()
                .and_then(|t| system_time(t.0))
            else {
                continue;
            };
            if let Some(object) = object(context, kind, &meta) {
                out.push(DeletingObject {
                    object,
                    deletion_requested: at,
                    finalizers: meta.finalizers.unwrap_or_default(),
                });
            }
        }
        match next {
            Some(token) => params = ListParams::default().limit(500).continue_token(&token),
            None => return Ok(out),
        }
    }
}

/// IR-6: objects of the kinds the app knows that have a deletion time and their finalizers.
pub(super) fn deleting(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<DeletingObject>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "objects being deleted").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let c = &context;
        let results = futures::join!(
            deleting_of(api_of::<Pod>(&client, &scope), c, ResourceKind::Pod),
            deleting_of(
                api_of::<PersistentVolumeClaim>(&client, &scope),
                c,
                ResourceKind::PersistentVolumeClaim
            ),
            deleting_of(
                api_of::<Deployment>(&client, &scope),
                c,
                ResourceKind::Deployment
            ),
            deleting_of(
                api_of::<StatefulSet>(&client, &scope),
                c,
                ResourceKind::StatefulSet
            ),
            deleting_of(
                api_of::<DaemonSet>(&client, &scope),
                c,
                ResourceKind::DaemonSet
            ),
            deleting_of(api_of::<Service>(&client, &scope), c, ResourceKind::Service),
            deleting_of(api_of::<Job>(&client, &scope), c, ResourceKind::Job),
            deleting_of(api_of::<Ingress>(&client, &scope), c, ResourceKind::Ingress),
            deleting_of(
                Api::<Namespace>::all(client.clone()),
                c,
                ResourceKind::Namespace
            ),
            deleting_of(
                Api::<PersistentVolume>::all(client.clone()),
                c,
                ResourceKind::PersistentVolume
            ),
        );
        let names = [
            "Pods",
            "PersistentVolumeClaims",
            "Deployments",
            "StatefulSets",
            "DaemonSets",
            "Services",
            "Jobs",
            "Ingresses",
            "Namespaces",
            "PersistentVolumes",
        ];
        let all = [
            results.0, results.1, results.2, results.3, results.4, results.5, results.6, results.7,
            results.8, results.9,
        ];
        let (mut rows, mut failed) = (Vec::new(), Vec::new());
        for (name, r) in names.iter().zip(all) {
            match r {
                Ok(found) => rows.extend(found),
                Err(e) => failed.push(failure(&e, name, &scope)),
            }
        }
        rows.sort_by(|a, b| a.object.cmp(&b.object));
        gather(rows, failed, names.len())
    })
}

// --- IR-7: load balancers and volumes ----------------------------------------------------------

/// IR-7: `LoadBalancer` Services and whether they have an address.
pub(super) fn load_balancers(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<ServiceLoadBalancer>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "load balancers").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let services = match pages(api_of::<Service>(&client, &scope)).await {
            Ok(s) => s,
            Err(e) => return QueryResult::Error(e.to_query_error(&target(&context, "Service"))),
        };
        let mut rows: Vec<ServiceLoadBalancer> = services
            .iter()
            .filter(|s| s.spec.as_ref().and_then(|p| p.type_.as_deref()) == Some("LoadBalancer"))
            .filter_map(|s| {
                let created = s
                    .metadata
                    .creation_timestamp
                    .as_ref()
                    .and_then(|t| system_time(t.0))?;
                let ingress = s
                    .status
                    .as_ref()
                    .and_then(|st| st.load_balancer.as_ref())
                    .and_then(|lb| lb.ingress.as_ref());
                Some(ServiceLoadBalancer {
                    service: object(&context, ResourceKind::Service, &s.metadata)?,
                    created,
                    has_address: ingress.is_some_and(|i| !i.is_empty()),
                })
            })
            .collect();
        rows.sort_by(|a, b| a.service.cmp(&b.service));
        read_scoped(rows, ResultScope::Complete)
    })
}

fn target(context: &ContextId, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: kind.to_owned(),
        name: None,
    }
}

fn phase(text: Option<&str>) -> Option<VolumePhase> {
    Some(match text? {
        "Pending" => VolumePhase::Pending,
        "Available" => VolumePhase::Available,
        "Bound" => VolumePhase::Bound,
        "Released" => VolumePhase::Released,
        "Failed" => VolumePhase::Failed,
        "Lost" => VolumePhase::Lost,
        other => VolumePhase::Other(other.to_owned()),
    })
}

/// IR-7: volume and claim phases.
pub(super) fn volumes(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<VolumeState>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "volumes").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let (volumes, claims) = futures::join!(
            pages(Api::<PersistentVolume>::all(client.clone())),
            pages(api_of::<PersistentVolumeClaim>(&client, &scope)),
        );
        let (mut rows, mut failed) = (Vec::new(), Vec::new());
        match volumes {
            Ok(found) => rows.extend(found.iter().filter_map(|v| {
                Some(VolumeState {
                    object: object(&context, ResourceKind::PersistentVolume, &v.metadata)?,
                    phase: phase(v.status.as_ref()?.phase.as_deref())?,
                })
            })),
            Err(e) => failed.push(failure(&e, "PersistentVolumes", &scope)),
        }
        match claims {
            Ok(found) => rows.extend(found.iter().filter_map(|v| {
                Some(VolumeState {
                    object: object(&context, ResourceKind::PersistentVolumeClaim, &v.metadata)?,
                    phase: phase(v.status.as_ref()?.phase.as_deref())?,
                })
            })),
            Err(e) => failed.push(failure(&e, "PersistentVolumeClaims", &scope)),
        }
        rows.sort_by(|a, b| a.object.cmp(&b.object));
        gather(rows, failed, 2)
    })
}

// --- IR-8: disruption budgets and operator conditions ------------------------------------------

/// IR-8: disruption budgets.
pub(super) fn budgets(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<BudgetState>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "disruption budgets").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        match pages(api_of::<PodDisruptionBudget>(&client, &scope)).await {
            Err(e) => {
                QueryResult::Error(e.to_query_error(&target(&context, "PodDisruptionBudget")))
            }
            Ok(all) => {
                let mut rows: Vec<BudgetState> = all
                    .iter()
                    .filter_map(|b| {
                        let status = b.status.as_ref()?;
                        let since = status
                            .conditions
                            .iter()
                            .flatten()
                            .find(|c| c.type_ == "DisruptionAllowed" && c.status == "False")
                            .and_then(|c| system_time(c.last_transition_time.0));
                        Some(BudgetState {
                            anchor: namespace_anchor(&context, b.metadata.namespace.as_deref()?),
                            budget: b.metadata.name.clone()?,
                            disruptions_allowed: status.disruptions_allowed,
                            blocked_since: since,
                        })
                    })
                    .collect();
                rows.sort_by(|a, b| (&a.anchor, &a.budget).cmp(&(&b.anchor, &b.budget)));
                read_scoped(rows, ResultScope::Complete)
            }
        }
    })
}

/// One family's kinds, and the condition that says it is working.
const OPERATOR_KINDS: [(OperatorKind, &str, &str, &str, &str, &str); 4] = [
    (
        OperatorKind::CertManager,
        "cert-manager.io",
        "v1",
        "Certificate",
        "certificates",
        "Ready",
    ),
    (
        OperatorKind::Flux,
        "kustomize.toolkit.fluxcd.io",
        "v1",
        "Kustomization",
        "kustomizations",
        "Ready",
    ),
    (
        OperatorKind::Flux,
        "helm.toolkit.fluxcd.io",
        "v2",
        "HelmRelease",
        "helmreleases",
        "Ready",
    ),
    (
        OperatorKind::GatewayApi,
        "gateway.networking.k8s.io",
        "v1",
        "Gateway",
        "gateways",
        "Programmed",
    ),
];

fn false_conditions(
    kind: (OperatorKind, &str, &str, &str, &str, &str),
    context: &ContextId,
    items: &[DynamicObject],
    skipped: &mut Vec<String>,
) -> Vec<OperatorCondition> {
    let (operator, _, _, resource, _, wanted) = kind;
    let mut out = Vec::new();
    for item in items {
        let (Some(ns), Some(name)) = (
            item.metadata.namespace.as_deref(),
            item.metadata.name.as_deref(),
        ) else {
            continue;
        };
        let conditions = item
            .data
            .get("status")
            .and_then(|s| s.get("conditions"))
            .and_then(|c| c.as_array());
        let Some(found) = conditions
            .into_iter()
            .flatten()
            .find(|c| c.get("type").and_then(|t| t.as_str()) == Some(wanted))
        else {
            continue;
        };
        if found.get("status").and_then(|s| s.as_str()) != Some("False") {
            continue;
        }
        let at = found
            .get("lastTransitionTime")
            .and_then(|t| t.as_str())
            .and_then(super::convert::parse_time);
        let Some(false_since) = at else {
            skipped.push(format!("{resource} {ns}/{name}: no transition time"));
            continue;
        };
        out.push(OperatorCondition {
            operator,
            anchor: namespace_anchor(context, ns),
            subject: format!("{resource}/{name}"),
            condition: wanted.to_owned(),
            reason: found
                .get("reason")
                .and_then(|r| r.as_str())
                .unwrap_or_default()
                .to_owned(),
            false_since,
        });
    }
    out
}

/// IR-8: operators' resources whose working condition is false. A kind whose definition is not
/// installed is skipped (it is "not installed", not a failure); a refused list is named.
pub(super) fn operator_conditions(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<OperatorCondition>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "operator conditions").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let lists = OPERATOR_KINDS.iter().map(|k| {
            let gvk = GroupVersionKind::gvk(k.1, k.2, k.3);
            let resource = ApiResource::from_gvk_with_plural(&gvk, k.4);
            let api: Api<DynamicObject> = match &scope {
                ReadScope::One(ns) => Api::namespaced_with(client.clone(), ns, &resource),
                ReadScope::All => Api::all_with(client.clone(), &resource),
            };
            async move { call(api.list(&ListParams::default().limit(500))).await }
        });
        let results = join_all(lists).await;
        let (mut rows, mut failed, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
        let mut asked = 0;
        for (kind, result) in OPERATOR_KINDS.iter().zip(results) {
            match result {
                Ok(list) => {
                    asked += 1;
                    rows.extend(false_conditions(*kind, &context, &list.items, &mut skipped));
                }
                // The kind is not installed here: nothing to check, nothing wrong.
                Err(e) if e.status_code() == Some(404) => {}
                Err(e) => {
                    asked += 1;
                    failed.push(failure(&e, kind.3, &scope));
                }
            }
        }
        if asked == 0 {
            return QueryResult::Unsupported {
                reason: "no operator (cert-manager, Flux, Gateway API) is installed".to_owned(),
            };
        }
        failed.extend(skipped);
        rows.sort_by(|a, b| (&a.anchor, &a.subject).cmp(&(&b.anchor, &b.subject)));
        gather_some(rows, failed, asked)
    })
}

/// An `APIService` that is not `Available`, if it is one; `Err` names one whose state cannot be
/// told. A local one (no `spec.service`) is served by the API server itself and is skipped.
fn unavailable(
    item: &DynamicObject,
    context: &ContextId,
) -> Result<Option<kubecortex_core::sre::ApiServiceState>, String> {
    let Some(name) = item.metadata.name.as_deref() else {
        return Ok(None);
    };
    let found = item
        .data
        .get("status")
        .and_then(|s| s.get("conditions"))
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
        .find(|c| c.get("type").and_then(|t| t.as_str()) == Some("Available"));
    let Some(found) = found else {
        return Ok(None);
    };
    if found.get("status").and_then(|s| s.as_str()) != Some("False") {
        return Ok(None);
    }
    let service = item.data.get("spec").and_then(|s| s.get("service"));
    let (Some(ns), Some(svc)) = (
        service
            .and_then(|s| s.get("namespace"))
            .and_then(|v| v.as_str()),
        service.and_then(|s| s.get("name")).and_then(|v| v.as_str()),
    ) else {
        return Ok(None);
    };
    let Some(false_since) = found
        .get("lastTransitionTime")
        .and_then(|t| t.as_str())
        .and_then(super::convert::parse_time)
    else {
        return Err(format!("APIService {name}: no transition time"));
    };
    let text = |k: &str| {
        found
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    Ok(Some(kubecortex_core::sre::ApiServiceState {
        name: name.to_owned(),
        backing: ObjectRef {
            context: context.clone(),
            namespace: Some(ns.to_owned()),
            kind: ResourceKind::Service,
            name: svc.to_owned(),
        },
        reason: text("reason"),
        message: text("message"),
        false_since,
    }))
}

/// The `Available` condition of each `APIService` that is False. `APIService`s are cluster-wide,
/// so the scope does not narrow the list. A kind that is not served is "nothing to check".
pub(super) fn api_services(
    cache: Arc<ClientCache>,
    context: ContextId,
) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ApiServiceState>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "aggregated APIs").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let gvk = GroupVersionKind::gvk("apiregistration.k8s.io", "v1", "APIService");
        let resource = ApiResource::from_gvk_with_plural(&gvk, "apiservices");
        let api: Api<DynamicObject> = Api::all_with(client, &resource);
        let list = match call(api.list(&ListParams::default().limit(500))).await {
            Ok(l) => l,
            Err(e) if e.status_code() == Some(404) => {
                return QueryResult::Unsupported {
                    reason: "this server does not serve APIService".to_owned(),
                };
            }
            Err(e) => {
                return QueryResult::Unsupported {
                    reason: failure(&e, "APIService", &ReadScope::All),
                };
            }
        };
        let (mut rows, mut skipped) = (Vec::new(), Vec::new());
        for item in &list.items {
            match unavailable(item, &context) {
                Ok(Some(row)) => rows.push(row),
                Ok(None) => {}
                Err(why) => skipped.push(why),
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        let scope = if skipped.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing: skipped }
        };
        read_scoped(rows, scope)
    })
}

/// Like [`gather`], with `tried` the kinds that answered or failed.
fn gather_some<T>(rows: Vec<T>, failed: Vec<String>, tried: usize) -> QueryResult<Vec<T>> {
    let only_failures = failed.len() >= tried && rows.is_empty() && tried > 0;
    if only_failures {
        return QueryResult::Unsupported {
            reason: format!("nothing could be listed ({})", failed.join("; ")),
        };
    }
    gather(rows, failed, usize::MAX)
}

// --- IR-3: each pod's controlling workload -----------------------------------------------------

fn controller_of(meta: &ObjectMeta) -> Option<(&str, &str, &str)> {
    meta.owner_references
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|r| r.controller == Some(true))
        .map(|r| (r.kind.as_str(), r.name.as_str(), r.uid.as_str()))
}

/// IR-3: the controlling Deployment, `StatefulSet`, `DaemonSet` or Job of each pod, resolved
/// through its `ReplicaSet` by uid. A chain that ends elsewhere is `None`, never guessed from names.
pub(super) fn pod_controllers(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<PodController>>> {
    Box::pin(async move {
        let client = match client_for(&cache, &context, "pod owners").await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let (pods, sets) = futures::join!(
            pages_meta(api_of::<Pod>(&client, &scope)),
            pages_meta(api_of::<ReplicaSet>(&client, &scope)),
        );
        let pods = match pods {
            Ok(p) => p,
            Err(e) => return QueryResult::Error(e.to_query_error(&target(&context, "Pod"))),
        };
        let (sets, set_failure) = match sets {
            Ok(s) => (s, None),
            Err(e) => (Vec::new(), Some(failure(&e, "ReplicaSets", &scope))),
        };
        let mut rows: Vec<PodController> = pods
            .iter()
            .filter_map(|meta| {
                let pod = object(&context, ResourceKind::Pod, meta)?;
                let workload = controller_of(meta).and_then(|(kind, name, uid)| {
                    let (kind, name) = if kind == "ReplicaSet" {
                        let set = sets.iter().find(|s| s.uid.as_deref() == Some(uid))?;
                        let (k, n, _) = controller_of(set)?;
                        (k, n)
                    } else {
                        (kind, name)
                    };
                    Some(ObjectRef {
                        context: context.clone(),
                        namespace: pod.namespace.clone(),
                        kind: owner_kind(kind)?,
                        name: name.to_owned(),
                    })
                });
                Some(PodController { pod, workload })
            })
            .collect();
        rows.sort_by(|a, b| a.pod.cmp(&b.pod));
        let scope = match set_failure {
            None => ResultScope::Complete,
            Some(why) => ResultScope::Partial { missing: vec![why] },
        };
        read_scoped(rows, scope)
    })
}

fn owner_kind(kind: &str) -> Option<ResourceKind> {
    Some(match kind {
        "Deployment" => ResourceKind::Deployment,
        "StatefulSet" => ResourceKind::StatefulSet,
        "DaemonSet" => ResourceKind::DaemonSet,
        "Job" => ResourceKind::Job,
        "CronJob" => ResourceKind::CronJob,
        _ => return None,
    })
}

/// The metadata of every object of a kind, to the last page.
async fn pages_meta<K>(api: Api<K>) -> Result<Vec<ObjectMeta>, CallError>
where
    K: Resource + Clone + serde::de::DeserializeOwned + Debug,
{
    let mut all = Vec::new();
    let mut params = ListParams::default().limit(500);
    loop {
        let page = call(api.list_metadata(&params)).await?;
        let next = page.metadata.continue_.filter(|t| !t.is_empty());
        all.extend(page.items.into_iter().map(|i| i.metadata));
        match next {
            Some(token) => params = ListParams::default().limit(500).continue_token(&token),
            None => return Ok(all),
        }
    }
}

#[cfg(test)]
mod tests;
