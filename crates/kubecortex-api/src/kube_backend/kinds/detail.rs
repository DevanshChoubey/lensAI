//! `get_kind_detail`: the object is read fresh, its row is rebuilt by the list's converter, and
//! the kind-specific sections come from `detail_sections`. A secondary list that cannot be read
//! (a 403 on pods, say) becomes a note in that section and a `Partial` scope naming it, never
//! an empty section (rules A1, A2).

use super::access_rows::bound_roles_unknown;
use super::common::{selector_terms, unknown};
use super::detail_sections::{self as sections, note};
use super::{network_rows, rows};
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::kube_backend::classify::query_error;
use crate::kube_backend::kube_error::call;
use crate::kube_backend::raw_watch::Converted;
use crate::kube_backend::reads::read_scoped;
use kubecortex_core::{
    Cell, ContextId, DetailSection, KindDetail, KindList, KindRow, ObjectRef, QueryError,
    QueryErrorKind, QueryResult, ResourceKind, ResultScope,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Pod, Service, ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use kubecortex_kube::k8s_openapi::{NamespaceResourceScope, serde::de::DeserializeOwned};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client, Resource};
use std::fmt::Debug;
use std::sync::Arc;

/// How many recent jobs a cron job's panel lists.
const RECENT_JOBS: usize = 5;

/// What a panel is made of before the scope is settled.
struct Built {
    row: KindRow,
    sections: Vec<DetailSection>,
    /// Secondary reads that failed, each "what: why".
    missing: Vec<String>,
}

/// A failure of the primary read or of the object itself.
type Stop = Box<QueryResult<KindDetail>>;

fn row_of(converted: Converted<KindRow>, shown: &kubecortex_core::Target) -> Result<KindRow, Stop> {
    converted.1.map_err(|e| {
        Box::new(QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: shown.clone(),
            message: e.to_string(),
        }))
    })
}

async fn fetch<K>(
    api: Api<K>,
    target: &ObjectRef,
    shown: &kubecortex_core::Target,
) -> Result<K, Stop>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug,
{
    call(api.get(&target.name))
        .await
        .map_err(|e| Box::new(QueryResult::Error(e.to_query_error(shown))))
}

fn namespaced<K>(client: &Client, namespace: &str) -> Api<K>
where
    K: Resource<DynamicType = (), Scope = NamespaceResourceScope>,
{
    Api::namespaced(client.clone(), namespace)
}

/// Lists a secondary kind. A failure is recorded in `missing` and gives `None`.
async fn list_of<K>(
    api: Api<K>,
    params: ListParams,
    what: &str,
    missing: &mut Vec<String>,
) -> Option<Vec<K>>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug,
{
    match call(api.list(&params)).await {
        Ok(list) => Some(list.items),
        Err(error) => {
            missing.push(format!("{what}: {}", failure_reason(&error)));
            None
        }
    }
}

/// Why a secondary read failed, in words that do not quote the server.
pub(in crate::kube_backend) fn failure_reason(
    error: &crate::kube_backend::kube_error::CallError,
) -> String {
    match error.status_code() {
        Some(403) => "forbidden".to_owned(),
        Some(code) => format!("HTTP {code}"),
        None => "the cluster did not answer".to_owned(),
    }
}

fn unreadable(title: &str, missing: &[String]) -> DetailSection {
    note(
        title,
        format!(
            "Could not be read ({}).",
            missing.last().map_or("unknown", String::as_str)
        ),
    )
}

fn selector_params(selector: Option<&LabelSelector>, fallback: &str) -> Result<ListParams, String> {
    let terms = match selector {
        Some(s) => selector_terms(s)?,
        None => Vec::new(),
    };
    let query = if terms.is_empty() {
        fallback.to_owned()
    } else {
        terms.join(",")
    };
    if query.is_empty() {
        return Err("the selector is empty and would match every pod".to_owned());
    }
    Ok(ListParams::default().labels(&query))
}

async fn pods_for(
    client: &Client,
    context: &ContextId,
    namespace: &str,
    params: Result<ListParams, String>,
    missing: &mut Vec<String>,
) -> DetailSection {
    let params = match params {
        Ok(p) => p,
        Err(why) => {
            missing.push(format!("Pods: {why}"));
            return unreadable("Pods", missing);
        }
    };
    match list_of(
        namespaced::<Pod>(client, namespace),
        params,
        "Pods",
        missing,
    )
    .await
    {
        Some(pods) => sections::pods_section(context, namespace, &pods),
        None => unreadable("Pods", missing),
    }
}

fn namespace_of(target: &ObjectRef, shown: &kubecortex_core::Target) -> Result<String, Stop> {
    target.namespace.clone().ok_or_else(|| {
        Box::new(QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: shown.clone(),
            message: format!("{} {} needs a namespace", target.kind, target.name),
        }))
    })
}

/// One panel's row and sections.
type Panel = (KindRow, Vec<DetailSection>);

struct Ctx<'a> {
    client: &'a Client,
    target: &'a ObjectRef,
    shown: kubecortex_core::Target,
    missing: Vec<String>,
}

impl Ctx<'_> {
    fn namespace(&self) -> Result<String, Stop> {
        namespace_of(self.target, &self.shown)
    }

    fn context(&self) -> &ContextId {
        &self.target.context
    }
}

async fn stateful_set(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: StatefulSet = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let params = selector_params(o.spec.as_ref().map(|s| &s.selector), "");
    let pods = pods_for(cx.client, &cx.target.context, &ns, params, &mut cx.missing).await;
    Ok((row_of(rows::stateful_set(&o), &cx.shown)?, vec![pods]))
}

async fn daemon_set(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: DaemonSet = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let params = selector_params(o.spec.as_ref().map(|s| &s.selector), "");
    let pods = pods_for(cx.client, &cx.target.context, &ns, params, &mut cx.missing).await;
    Ok((row_of(rows::daemon_set(&o), &cx.shown)?, vec![pods]))
}

async fn job(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: Job = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let fallback = format!("job-name={}", cx.target.name);
    let params = selector_params(o.spec.as_ref().and_then(|s| s.selector.as_ref()), &fallback);
    let mut all = vec![pods_for(cx.client, &cx.target.context, &ns, params, &mut cx.missing).await];
    all.extend(sections::job_failure(&o));
    Ok((row_of(rows::job(&o), &cx.shown)?, all))
}

async fn cron_job(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: CronJob = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let jobs = list_of(
        namespaced::<Job>(cx.client, &ns),
        ListParams::default(),
        "Jobs",
        &mut cx.missing,
    )
    .await;
    let section = match jobs {
        Some(jobs) => sections::recent_jobs(&o, &jobs, RECENT_JOBS),
        None => unreadable("Recent jobs", &cx.missing),
    };
    Ok((row_of(rows::cron_job(&o), &cx.shown)?, vec![section]))
}

async fn ingress(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: Ingress = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::ingress(&o), &cx.shown)?,
        sections::ingress_sections(cx.context(), &o),
    ))
}

async fn network_policy(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: NetworkPolicy = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::network_policy(&o), &cx.shown)?,
        sections::network_policy_sections(&o),
    ))
}

async fn config_map(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: ConfigMap = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::config_map(&o), &cx.shown)?,
        sections::config_map_sections(&o),
    ))
}

async fn autoscaler(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: HorizontalPodAutoscaler =
        fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::hpa(&o), &cx.shown)?,
        sections::hpa_sections(cx.context(), &o),
    ))
}

async fn claim(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: PersistentVolumeClaim = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::pvc(&o), &cx.shown)?,
        sections::pvc_sections(cx.context(), &o),
    ))
}

async fn volume(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let o: PersistentVolume = fetch(Api::all(cx.client.clone()), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::pv(&o), &cx.shown)?,
        sections::pv_sections(cx.context(), &o),
    ))
}

async fn storage_class(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let o: StorageClass = fetch(Api::all(cx.client.clone()), cx.target, &cx.shown).await?;
    Ok((
        row_of(rows::storage_class(&o), &cx.shown)?,
        sections::storage_class_sections(&o),
    ))
}

async fn role_binding(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: RoleBinding = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let section = sections::subjects_section(o.subjects.as_ref());
    Ok((row_of(rows::role_binding(&o), &cx.shown)?, vec![section]))
}

async fn cluster_role_binding(cx: &Ctx<'_>) -> Result<Panel, Stop> {
    let o: ClusterRoleBinding = fetch(Api::all(cx.client.clone()), cx.target, &cx.shown).await?;
    let section = sections::subjects_section(o.subjects.as_ref());
    Ok((
        row_of(rows::cluster_role_binding(&o), &cx.shown)?,
        vec![section],
    ))
}

async fn build(client: &Client, target: &ObjectRef) -> Result<Built, Stop> {
    let mut cx = Ctx {
        client,
        target,
        shown: target_of(target),
        missing: Vec::new(),
    };
    let (row, sections) = match target.kind {
        ResourceKind::StatefulSet => stateful_set(&mut cx).await?,
        ResourceKind::DaemonSet => daemon_set(&mut cx).await?,
        ResourceKind::Job => job(&mut cx).await?,
        ResourceKind::CronJob => cron_job(&mut cx).await?,
        ResourceKind::Service => service(&mut cx).await?,
        ResourceKind::ServiceAccount => service_account(&mut cx).await?,
        ResourceKind::Ingress => ingress(&cx).await?,
        ResourceKind::NetworkPolicy => network_policy(&cx).await?,
        ResourceKind::ConfigMap => config_map(&cx).await?,
        ResourceKind::HorizontalPodAutoscaler => autoscaler(&cx).await?,
        ResourceKind::PersistentVolumeClaim => claim(&cx).await?,
        ResourceKind::PersistentVolume => volume(&cx).await?,
        ResourceKind::StorageClass => storage_class(&cx).await?,
        ResourceKind::RoleBinding => role_binding(&cx).await?,
        ResourceKind::ClusterRoleBinding => cluster_role_binding(&cx).await?,
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::Secret => {
            return Err(Box::new(QueryResult::Unsupported {
                reason: format!(
                    "{} has its own detail view, not the generic one",
                    target.kind
                ),
            }));
        }
    };
    Ok(Built {
        row,
        sections,
        missing: cx.missing,
    })
}

async fn service(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: Service = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let label = format!("kubernetes.io/service-name={}", cx.target.name);
    let params = ListParams::default().labels(&label);
    let slices = list_of(
        namespaced::<EndpointSlice>(cx.client, &ns),
        params,
        "EndpointSlices",
        &mut cx.missing,
    )
    .await;
    let mut out = Vec::new();
    out.extend(sections::service_ports(&o));
    let cell = if let Some(list) = &slices {
        out.extend(sections::endpoints_sections(cx.context(), &ns, list));
        match sections::endpoint_counts(list) {
            Ok(counts) => network_rows::endpoints_cell(&o, counts),
            Err(why) => unknown(why),
        }
    } else {
        out.push(unreadable("Endpoints", &cx.missing));
        unknown(format!("endpoint slices: {}", last(&cx.missing)))
    };
    Ok((row_of(rows::service_with(&o, cell), &cx.shown)?, out))
}

fn last(missing: &[String]) -> &str {
    missing.last().map_or("unavailable", String::as_str)
}

async fn service_account(cx: &mut Ctx<'_>) -> Result<Panel, Stop> {
    let ns = cx.namespace()?;
    let o: ServiceAccount = fetch(namespaced(cx.client, &ns), cx.target, &cx.shown).await?;
    let all = ListParams::default();
    let bindings = list_of(
        Api::<RoleBinding>::all(cx.client.clone()),
        all.clone(),
        "RoleBindings",
        &mut cx.missing,
    )
    .await;
    let cluster = list_of(
        Api::<ClusterRoleBinding>::all(cx.client.clone()),
        all,
        "ClusterRoleBindings",
        &mut cx.missing,
    )
    .await;
    let mut out = Vec::new();
    let cell = if let (Some(b), Some(c)) = (&bindings, &cluster) {
        let (section, count) = sections::bound_role_rows(&ns, &cx.target.name, b, c);
        out.push(section);
        count
    } else {
        out.push(unreadable("Bound roles", &cx.missing));
        bound_roles_unknown(last(&cx.missing))
    };
    out.extend(sections::pull_secrets_section(cx.context(), &o));
    Ok((
        row_of(rows::service_account_with(&o, cell), &cx.shown)?,
        out,
    ))
}

/// The facts under the title: every column after Name, with the row's cell.
pub(super) fn facts_of(row: &KindRow) -> Vec<(String, Cell)> {
    let Some(kind) = row.kind else {
        return Vec::new();
    };
    let Some(list) = KindList::of_kind(kind) else {
        return Vec::new();
    };
    list.columns()
        .iter()
        .zip(row.cells.iter())
        .skip(1)
        .map(|(label, cell)| ((*label).to_owned(), cell.clone()))
        .collect()
}

/// The scope of a panel: partial when a secondary read failed.
pub(super) fn scope_of(missing: Vec<String>) -> ResultScope {
    if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    }
}

/// Reads the detail of one object of the generic lists.
pub(in crate::kube_backend) fn get_kind_detail(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
) -> BoxFuture<QueryResult<KindDetail>> {
    let target = target.clone();
    Box::pin(async move {
        let shown = target_of(&target);
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        match build(&client, &target).await {
            Ok(built) => {
                let facts = facts_of(&built.row);
                let scope = scope_of(built.missing);
                read_scoped(
                    KindDetail {
                        row: built.row,
                        facts,
                        sections: built.sections,
                    },
                    scope,
                )
            }
            Err(stop) => *stop,
        }
    })
}
