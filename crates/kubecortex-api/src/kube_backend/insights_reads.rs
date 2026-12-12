//! The Vulnerabilities reads (Wave 40, IR-W40-INS-1 and -2): Trivy Operator's
//! `VulnerabilityReport` summaries and the containers running now, and one full report.
//!
//! The CRD is looked for first (absent is "not installed", a refused list is "not readable").
//! The reports are listed in pages as text and read by [`kubecortex_core::parse_summaries`],
//! which skips each report's findings unparsed; a full report is fetched only when opened.
//! Pods are reduced to workload, image and digest (no environment, command or volume).

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once"
)]

use super::classify::query_error;
use super::delivery::probe_one;
use super::kube_error::call;
use super::reads::read_value;
use crate::backend::BoxFuture;
use kubecortex_core::{
    ContextId, KindProbe, OperatorPresence, QueryError, QueryErrorKind, QueryResult, ReportDetail,
    ReportKey, ReportSummary, RunningContainer, Target, VulnRead, WorkloadName, parse_report,
    parse_summaries,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::ReplicaSet;
use kubecortex_kube::k8s_openapi::api::batch::v1::Job;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::Request;
use kubecortex_kube::kube::{Api, Client};
use std::collections::BTreeMap;
use std::sync::Arc;

const GROUP: &str = "aquasecurity.github.io";
const VERSION: &str = "v1alpha1";
const PLURAL: &str = "vulnerabilityreports";
/// Reports per page: each may carry hundreds of findings.
const PAGE: u32 = 100;
/// Pages read before the list stops and says so.
const MAX_PAGES: usize = 200;

fn probe() -> KindProbe {
    KindProbe {
        label: "Trivy Operator".to_owned(),
        crd_name: format!("{PLURAL}.{GROUP}"),
        group: GROUP.to_owned(),
        plural: PLURAL.to_owned(),
        known_versions: vec![VERSION.to_owned()],
    }
}

fn target(context: &ContextId, kind: &str, namespace: Option<&str>, name: Option<&str>) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: kind.to_owned(),
        name: name.map(str::to_owned),
    }
}

#[derive(serde::Deserialize)]
struct PageMeta {
    #[serde(default)]
    metadata: Continue,
}

#[derive(serde::Deserialize, Default)]
struct Continue {
    #[serde(default, rename = "continue")]
    token: Option<String>,
}

/// The controller owner of `meta`: `(kind, name, uid)`.
fn controller(meta: &ObjectMeta) -> Option<(String, String, String)> {
    meta.owner_references
        .iter()
        .flatten()
        .find(|r| r.controller == Some(true))
        .map(|r| (r.kind.clone(), r.name.clone(), r.uid.clone()))
}

/// By uid: an owner's name and its own controller (kind, name), when it has one.
type Owners = BTreeMap<String, (String, Option<(String, String)>)>;

/// The workload a pod belongs to, through controller references by uid (never by name): a
/// `ReplicaSet` to its Deployment, a Job to its `CronJob`, otherwise the controller itself, or the
/// pod when it has none.
fn workload_of(pod: &Pod, replica_sets: &Owners, jobs: &Owners) -> WorkloadName {
    let namespace = pod.metadata.namespace.clone().unwrap_or_default();
    let (kind, name) = match controller(&pod.metadata) {
        None => (
            "Pod".to_owned(),
            pod.metadata.name.clone().unwrap_or_default(),
        ),
        Some((kind, name, uid)) => {
            let table = match kind.as_str() {
                "ReplicaSet" => Some(replica_sets),
                "Job" => Some(jobs),
                _ => None,
            };
            match table
                .and_then(|t| t.get(&uid))
                .and_then(|(_, owner)| owner.clone())
            {
                Some((owner_kind, owner_name)) => (owner_kind, owner_name),
                None => (kind, name),
            }
        }
    };
    WorkloadName {
        kind,
        namespace,
        name,
    }
}

/// The digest of a runtime `imageID` such as `docker-pullable://repo@sha256:...`.
fn digest_of(image_id: &str) -> Option<String> {
    image_id
        .rsplit_once('@')
        .map(|(_, d)| d.to_owned())
        .filter(|d| d.starts_with("sha256:"))
}

fn running_containers(
    pods: &[Pod],
    replica_sets: &[ReplicaSet],
    jobs: &[Job],
) -> Vec<RunningContainer> {
    let owners = |meta: &ObjectMeta| {
        let uid = meta.uid.clone()?;
        let name = meta.name.clone()?;
        Some((uid, (name, controller(meta).map(|(k, n, _)| (k, n)))))
    };
    let rs: BTreeMap<_, _> = replica_sets
        .iter()
        .filter_map(|r| owners(&r.metadata))
        .collect();
    let jb: BTreeMap<_, _> = jobs.iter().filter_map(|j| owners(&j.metadata)).collect();
    let mut out = Vec::new();
    for pod in pods {
        let workload = workload_of(pod, &rs, &jb);
        let statuses = pod
            .status
            .iter()
            .flat_map(|s| s.container_statuses.iter().flatten());
        for status in statuses {
            if status
                .state
                .as_ref()
                .and_then(|s| s.running.as_ref())
                .is_none()
            {
                continue;
            }
            let spec_image = pod
                .spec
                .iter()
                .flat_map(|s| s.containers.iter())
                .find(|c| c.name == status.name)
                .and_then(|c| c.image.clone());
            out.push(RunningContainer {
                workload: workload.clone(),
                image: spec_image.unwrap_or_else(|| status.image.clone()),
                digest: digest_of(&status.image_id),
            });
        }
    }
    out
}

/// Every report's summary, read page by page (each page is parsed and dropped before the next,
/// so findings are never held), with notes for what could not be read.
async fn list_reports(
    client: &Client,
    context: &ContextId,
) -> Result<(Vec<ReportSummary>, Vec<String>), QueryError> {
    let shown = target(context, "VulnerabilityReport", None, None);
    let mut reports = Vec::new();
    let mut notes = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut params = ListParams::default().limit(PAGE);
        if let Some(t) = &token {
            params = params.continue_token(t);
        }
        let path = format!("/apis/{GROUP}/{VERSION}/{PLURAL}");
        let request = Request::new(path)
            .list(&params)
            .map_err(|e| query_error(&shown, &format!("the request could not be built: {e}")))?;
        let text = call(client.request_text(request))
            .await
            .map_err(|e| e.to_query_error(&shown))?;
        let (page, bad) =
            parse_summaries(&text).map_err(|e| query_error(&shown, &e.to_string()))?;
        reports.extend(page);
        notes.extend(bad);
        token = serde_json::from_str::<PageMeta>(&text)
            .ok()
            .and_then(|p| p.metadata.token)
            .filter(|t| !t.is_empty());
        if token.is_none() {
            reports.sort_by(|a, b| a.key.cmp(&b.key));
            return Ok((reports, notes));
        }
    }
    notes.push(format!(
        "the list stopped after {MAX_PAGES} pages of {PAGE} reports; later reports are not shown"
    ));
    reports.sort_by(|a, b| a.key.cmp(&b.key));
    Ok((reports, notes))
}

async fn read_all(client: Client, context: ContextId) -> QueryResult<VulnRead> {
    let seen = match probe_one(client.clone(), &context, &probe()).await {
        Ok(p) => p.presence,
        Err(e) => return QueryResult::Error(e),
    };
    match seen {
        OperatorPresence::Installed { .. } => {}
        OperatorPresence::NotInstalled { crd } => {
            return read_value(VulnRead::NotInstalled { crd });
        }
        OperatorPresence::NotReadable { reason } => {
            return read_value(VulnRead::NotReadable { reason });
        }
        OperatorPresence::UnsupportedVersion { served, known } => {
            return read_value(VulnRead::NotReadable {
                reason: format!(
                    "the CRD serves {} and this app reads {}",
                    served.join(", "),
                    known.join(", ")
                ),
            });
        }
    }
    let (reports, unreadable) = match list_reports(&client, &context).await {
        Ok(x) => x,
        Err(e) if e.kind == QueryErrorKind::Forbidden => {
            return read_value(VulnRead::NotReadable {
                reason: format!("listing VulnerabilityReports is forbidden: {}", e.message),
            });
        }
        Err(e) => return QueryResult::Error(e),
    };
    let pods: Api<Pod> = Api::all(client.clone());
    let sets: Api<ReplicaSet> = Api::all(client.clone());
    let jobs: Api<Job> = Api::all(client);
    let shown = target(&context, "Pod", None, None);
    let params = ListParams::default();
    let (pods, sets, jobs) = futures::join!(
        call(pods.list(&params)),
        call(sets.list(&params)),
        call(jobs.list(&params))
    );
    let (pods, sets, jobs) = match (pods, sets, jobs) {
        (Ok(p), Ok(s), Ok(j)) => (p, s, j),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
            return QueryResult::Error(e.to_query_error(&shown));
        }
    };
    read_value(VulnRead::Reports {
        reports,
        running: running_containers(&pods.items, &sets.items, &jobs.items),
        unreadable,
    })
}

/// IR-W40-INS-1.
pub(super) fn vulnerability_reads(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<VulnRead>> {
    let context = context.clone();
    Box::pin(async move {
        let shown = target(&context, "CustomResourceDefinition", None, None);
        match cache.get(&context.0).await {
            Ok(client) => read_all(client, context).await,
            Err(message) => QueryResult::Error(query_error(&shown, &message)),
        }
    })
}

/// IR-W40-INS-2.
pub(super) fn vulnerability_report(
    cache: Arc<ClientCache>,
    context: &ContextId,
    key: ReportKey,
) -> BoxFuture<QueryResult<ReportDetail>> {
    let context = context.clone();
    Box::pin(async move {
        let shown = target(
            &context,
            "VulnerabilityReport",
            Some(&key.namespace),
            Some(&key.name),
        );
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let path = format!(
            "/apis/{GROUP}/{VERSION}/namespaces/{}/{PLURAL}/{}",
            key.namespace, key.name
        );
        let request = match Request::new(path)
            .get(&key.name, &kubecortex_kube::kube::api::GetParams::default())
        {
            Ok(r) => r,
            Err(e) => {
                return QueryResult::Error(query_error(
                    &shown,
                    &format!("the request could not be built: {e}"),
                ));
            }
        };
        match call(client.request_text(request)).await {
            Ok(body) => match parse_report(&body) {
                Ok(detail) => read_value(detail),
                Err(e) => QueryResult::Error(query_error(&shown, &e.to_string())),
            },
            Err(e) => QueryResult::Error(e.to_query_error(&shown)),
        }
    })
}
