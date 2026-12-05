//! Wave 17: a workload's owners and pods, resolved through owner references by controller uid
//! (owner decision 21), and a claim's facts, for the Metrics tabs. A pod is never matched to a
//! workload by its name: a `ReplicaSet` named `checkout-api-…` that another controller owns is not
//! checkout-api's.

use super::classify::query_error;
use super::convert::pod_phase;
use super::kube_error::call;
use super::reads::read_value;
use crate::backend::BoxFuture;
use crate::workload_logs::LogPod;
use kubecortex_core::{
    ClaimPhase, ObjectRef, PodOwnerKind, PvcFacts, QueryError, QueryResult, ResourceKind, Target,
    WorkloadOwners, WorkloadPod, WorkloadResolution,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, ReplicaSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::batch::v1::Job;
use kubecortex_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::ListParams;
use std::collections::BTreeSet;
use std::sync::Arc;

/// An object's controller reference (`controller: true`), as `(kind, uid)`.
fn controller(meta: &ObjectMeta) -> Option<(&str, &str)> {
    meta.owner_references
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|r: &&OwnerReference| r.controller == Some(true))
        .map(|r| (r.kind.as_str(), r.uid.as_str()))
}

/// One object as the resolution sees it: its name, uid and controller `(kind, uid)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Owned {
    pub(super) name: String,
    pub(super) uid: String,
    pub(super) controller: Option<(String, String)>,
}

/// One pod as the resolution sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PodFact {
    pub(super) owned: Owned,
    pub(super) phase: kubecortex_core::PodPhase,
    pub(super) node: Option<String>,
}

/// The `ReplicaSet`s a `Deployment` controls: those whose controller reference names the
/// Deployment's uid, scaled to zero or not, sorted by name. Never by name prefix.
pub(super) fn deployment_owners<'a>(
    deployment_uid: &str,
    replica_sets: &'a [Owned],
) -> Vec<&'a Owned> {
    let mut owned: Vec<&Owned> = replica_sets
        .iter()
        .filter(|rs| {
            rs.controller
                .as_ref()
                .is_some_and(|(kind, uid)| kind == "Deployment" && uid == deployment_uid)
        })
        .collect();
    owned.sort_by(|a, b| a.name.cmp(&b.name));
    owned
}

/// The pods whose controller is one of `owner_uids` with `owner_kind`, sorted by name.
pub(super) fn owned_pods(
    owner_kind: PodOwnerKind,
    owner_uids: &BTreeSet<&str>,
    pods: &[PodFact],
) -> Vec<WorkloadPod> {
    let mut owned: Vec<WorkloadPod> = pods
        .iter()
        .filter(|p| {
            p.owned.controller.as_ref().is_some_and(|(kind, uid)| {
                kind == owner_kind.as_str() && owner_uids.contains(uid.as_str())
            })
        })
        .map(|p| WorkloadPod {
            name: p.owned.name.clone(),
            phase: p.phase.clone(),
            node: p.node.clone(),
        })
        .collect();
    owned.sort_by(|a, b| a.name.cmp(&b.name));
    owned
}

fn owned(meta: &ObjectMeta) -> Owned {
    Owned {
        name: meta.name.clone().unwrap_or_default(),
        uid: meta.uid.clone().unwrap_or_default(),
        controller: controller(meta).map(|(k, u)| (k.to_owned(), u.to_owned())),
    }
}

fn pod_fact(pod: &Pod) -> PodFact {
    PodFact {
        owned: owned(&pod.metadata),
        phase: pod_phase(
            pod.status
                .as_ref()
                .and_then(|s| s.phase.as_deref())
                .unwrap_or("Unknown"),
        ),
        node: pod.spec.as_ref().and_then(|s| s.node_name.clone()),
    }
}

fn target_of(object: &ObjectRef) -> Target {
    Target {
        context: object.context.clone(),
        namespace: object.namespace.clone(),
        kind: object.kind.as_str().to_owned(),
        name: Some(object.name.clone()),
    }
}

fn unsupported<T>(reason: &str) -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: reason.to_owned(),
    }
}

type Owners = (PodOwnerKind, Vec<String>, BTreeSet<String>);

/// A workload's uid, read from the API.
async fn uid_of<K>(api: Api<K>, name: &str, target: &Target) -> Result<String, Box<QueryError>>
where
    K: kubecortex_kube::kube::Resource + Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    match call(api.get(name)).await {
        Ok(object) => object
            .meta()
            .uid
            .clone()
            .filter(|u| !u.is_empty())
            .ok_or_else(|| Box::new(query_error(target, "the workload has no uid"))),
        Err(e) => Err(Box::new(e.to_query_error(target))),
    }
}

/// The owners `kube_pod_owner` is matched against, and their uids for the pod list.
async fn owners_of(
    client: &kubecortex_kube::kube::Client,
    namespace: &str,
    workload: &ObjectRef,
    target: &Target,
) -> Result<Owners, Box<QueryResult<WorkloadResolution>>> {
    let name = workload.name.as_str();
    let single = |kind, uid: String| (kind, vec![name.to_owned()], BTreeSet::from([uid]));
    match workload.kind {
        ResourceKind::Deployment => {
            let api: Api<Deployment> = Api::namespaced(client.clone(), namespace);
            let uid = uid_of(api, name, target)
                .await
                .map_err(|e| Box::new(QueryResult::Error(*e)))?;
            let rs_api: Api<ReplicaSet> = Api::namespaced(client.clone(), namespace);
            let list = call(rs_api.list(&ListParams::default()))
                .await
                .map_err(|e| Box::new(QueryResult::Error(e.to_query_error(target))))?;
            let all: Vec<Owned> = list.items.iter().map(|rs| owned(&rs.metadata)).collect();
            let mine = deployment_owners(&uid, &all);
            Ok((
                PodOwnerKind::ReplicaSet,
                mine.iter().map(|o| o.name.clone()).collect(),
                mine.iter().map(|o| o.uid.clone()).collect(),
            ))
        }
        ResourceKind::StatefulSet => {
            let api: Api<StatefulSet> = Api::namespaced(client.clone(), namespace);
            let uid = uid_of(api, name, target)
                .await
                .map_err(|e| Box::new(QueryResult::Error(*e)))?;
            Ok(single(PodOwnerKind::StatefulSet, uid))
        }
        ResourceKind::DaemonSet => {
            let api: Api<DaemonSet> = Api::namespaced(client.clone(), namespace);
            let uid = uid_of(api, name, target)
                .await
                .map_err(|e| Box::new(QueryResult::Error(*e)))?;
            Ok(single(PodOwnerKind::DaemonSet, uid))
        }
        other @ (ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Node
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding) => Err(Box::new(unsupported(&format!(
            "workload metrics cover Deployments, StatefulSets and DaemonSets, not {}",
            other.as_str()
        )))),
    }
}

/// A workload's owners and current pods.
pub(super) fn workload_pods(
    cache: Arc<ClientCache>,
    workload: &ObjectRef,
) -> BoxFuture<QueryResult<WorkloadResolution>> {
    let workload = workload.clone();
    Box::pin(async move {
        let target = target_of(&workload);
        let Some(namespace) = workload.namespace.clone() else {
            return QueryResult::Error(query_error(&target, "a workload needs a namespace"));
        };
        let client = match cache.get(&workload.context.0).await {
            Ok(c) => c,
            Err(m) => return QueryResult::Error(query_error(&target, &m)),
        };
        let (owner_kind, owners, uids) =
            match owners_of(&client, &namespace, &workload, &target).await {
                Ok(o) => o,
                Err(result) => return *result,
            };
        let pods_api: Api<Pod> = Api::namespaced(client, &namespace);
        let pods = match call(pods_api.list(&ListParams::default())).await {
            Ok(l) => l,
            Err(e) => return QueryResult::Error(e.to_query_error(&target)),
        };
        let facts: Vec<PodFact> = pods.items.iter().map(pod_fact).collect();
        let uid_refs: BTreeSet<&str> = uids.iter().map(String::as_str).collect();
        read_value(WorkloadResolution {
            owners: WorkloadOwners {
                workload: workload.clone(),
                owner_kind,
                owners,
            },
            pods: owned_pods(owner_kind, &uid_refs, &facts),
        })
    })
}

/// The pods a workload controls with their containers, for its merged log stream. A `Job` owns its
/// pods itself.
pub(super) fn workload_log_pods(
    cache: Arc<ClientCache>,
    workload: &ObjectRef,
) -> BoxFuture<Result<Vec<LogPod>, QueryError>> {
    let workload = workload.clone();
    Box::pin(async move {
        let target = target_of(&workload);
        let Some(namespace) = workload.namespace.clone() else {
            return Err(query_error(&target, "a workload needs a namespace"));
        };
        let client = cache
            .get(&workload.context.0)
            .await
            .map_err(|m| query_error(&target, &m))?;
        let (kind, uids) = if workload.kind == ResourceKind::Job {
            let api: Api<Job> = Api::namespaced(client.clone(), &namespace);
            let uid = uid_of(api, &workload.name, &target).await.map_err(|e| *e)?;
            ("Job", BTreeSet::from([uid]))
        } else {
            match owners_of(&client, &namespace, &workload, &target).await {
                Ok((kind, _, uids)) => (kind.as_str(), uids),
                Err(result) => return Err(error_of(*result, &target)),
            }
        };
        let pods_api: Api<Pod> = Api::namespaced(client, &namespace);
        let pods = call(pods_api.list(&ListParams::default()))
            .await
            .map_err(|e| e.to_query_error(&target))?;
        Ok(log_pods(kind, &uids, &pods.items))
    })
}

/// The pods among `pods` whose controller is one of `uids`.
pub(super) fn log_pods(kind: &str, uids: &BTreeSet<String>, pods: &[Pod]) -> Vec<LogPod> {
    pods.iter()
        .filter(|pod| controller(&pod.metadata).is_some_and(|(k, u)| k == kind && uids.contains(u)))
        .map(|pod| LogPod {
            name: pod.metadata.name.clone().unwrap_or_default(),
            created: pod
                .metadata
                .creation_timestamp
                .as_ref()
                .and_then(|t| super::convert::system_time(t.0)),
            containers: super::ops::containers_of(pod),
        })
        .collect()
}

fn error_of<T>(result: QueryResult<T>, target: &Target) -> QueryError {
    match result {
        QueryResult::Error(error) => error,
        QueryResult::Unsupported { reason } => query_error(target, &reason),
        QueryResult::Value(_) => query_error(target, "the workload could not be read"),
    }
}

/// A claim's phase, requested size and bound volume.
pub(super) fn pvc_facts(
    cache: Arc<ClientCache>,
    claim: &ObjectRef,
) -> BoxFuture<QueryResult<PvcFacts>> {
    let claim = claim.clone();
    Box::pin(async move {
        let target = target_of(&claim);
        let Some(namespace) = claim.namespace.clone() else {
            return QueryResult::Error(query_error(&target, "a claim needs a namespace"));
        };
        let client = match cache.get(&claim.context.0).await {
            Ok(c) => c,
            Err(m) => return QueryResult::Error(query_error(&target, &m)),
        };
        let api: Api<PersistentVolumeClaim> = Api::namespaced(client, &namespace);
        match call(api.get(&claim.name)).await {
            Ok(pvc) => {
                let spec = pvc.spec.as_ref();
                read_value(PvcFacts {
                    claim: claim.clone(),
                    phase: ClaimPhase::from_status(
                        pvc.status
                            .as_ref()
                            .and_then(|s| s.phase.as_deref())
                            .unwrap_or("Pending"),
                    ),
                    requested: spec
                        .and_then(|s| s.resources.as_ref())
                        .and_then(|r| r.requests.as_ref())
                        .and_then(|r| r.get("storage"))
                        .map(|q| q.0.clone()),
                    volume: spec.and_then(|s| s.volume_name.clone()),
                })
            }
            Err(e) => QueryResult::Error(e.to_query_error(&target)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::PodPhase;

    fn o(name: &str, uid: &str, controller: Option<(&str, &str)>) -> Owned {
        Owned {
            name: name.to_owned(),
            uid: uid.to_owned(),
            controller: controller.map(|(k, u)| (k.to_owned(), u.to_owned())),
        }
    }

    fn pod(name: &str, controller: (&str, &str)) -> PodFact {
        PodFact {
            owned: o(name, &format!("uid-{name}"), Some(controller)),
            phase: PodPhase::Running,
            node: Some("ip-10-4-2-57.example.internal".to_owned()),
        }
    }

    #[test]
    fn a_deployments_replica_sets_are_found_by_controller_uid_not_by_name() {
        // provenance: derived from the Kubernetes owner reference rules (a ReplicaSet's
        // controller reference carries the Deployment's uid). checkout-api (uid d-1) owns
        // checkout-api-7d9f8c6b5 and checkout-api-6c8d4b7f2 (scaled to zero, still listed).
        // checkout-api-canary-5b7d9c starts with the same name but its controller is the
        // canary Deployment (uid d-2); checkout-api-orphan has no controller.
        let all = [
            o(
                "checkout-api-7d9f8c6b5",
                "rs-1",
                Some(("Deployment", "d-1")),
            ),
            o(
                "checkout-api-6c8d4b7f2",
                "rs-0",
                Some(("Deployment", "d-1")),
            ),
            o(
                "checkout-api-canary-5b7d9c",
                "rs-9",
                Some(("Deployment", "d-2")),
            ),
            o("checkout-api-orphan", "rs-8", None),
        ];
        let names: Vec<&str> = deployment_owners("d-1", &all)
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names, ["checkout-api-6c8d4b7f2", "checkout-api-7d9f8c6b5"]);
    }

    #[test]
    fn pods_belong_by_their_controllers_uid_and_kind() {
        let uids = BTreeSet::from(["rs-0", "rs-1"]);
        let pods = [
            pod("checkout-api-7d9f8c6b5-2xkqp", ("ReplicaSet", "rs-1")),
            pod("checkout-api-canary-5b7d9c-q8zt1", ("ReplicaSet", "rs-9")),
            // Right uid, wrong kind: never taken.
            pod("checkout-api-job-x", ("Job", "rs-1")),
            pod("checkout-api-6c8d4b7f2-aa1", ("ReplicaSet", "rs-0")),
        ];
        let names: Vec<String> = owned_pods(PodOwnerKind::ReplicaSet, &uids, &pods)
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(
            names,
            ["checkout-api-6c8d4b7f2-aa1", "checkout-api-7d9f8c6b5-2xkqp"]
        );
    }
}
