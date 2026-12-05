//! The built-in reads behind the scaling views (Wave 11): workloads, unschedulable pods and the
//! events that explain them, HPAs, and each node's do-not-disrupt mark. Typed objects from
//! `k8s-openapi`; kube is reached only through `kubecortex_kube` (rule C2).

use super::super::convert::system_time;
use super::super::kube_error::{CallError, call};
use super::hpa;
use super::owners::{ReplicaSetRead, Resolved, resolve};
use kubecortex_core::{
    ContextId, HpaDetail, NodeMark, OwnerLink, PendingPod, PodEvent, Protection, ScalableKind,
    Target, ToolRead, WorkloadInfo, WorkloadRef, managed_by,
};
use kubecortex_kube::k8s_openapi::api::apps::v1::{Deployment, ReplicaSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::core::v1::{Event, Node, Pod};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn target(context: &ContextId, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: kind.to_owned(),
        name: None,
    }
}

fn why(error: &CallError, shown: &Target) -> String {
    error.to_query_error(shown).message
}

fn owner_links(refs: Option<&Vec<OwnerReference>>) -> Vec<OwnerLink> {
    refs.into_iter()
        .flatten()
        .map(|o| OwnerLink {
            api_version: o.api_version.clone(),
            kind: o.kind.clone(),
            name: o.name.clone(),
            controller: o.controller.unwrap_or(false),
        })
        .collect()
}

/// Every `Deployment` and `StatefulSet`. A failure is the caller's error: without workloads there
/// is nothing to show rows for.
pub(super) async fn workloads(client: &Client) -> Result<Vec<WorkloadInfo>, CallError> {
    let mut out = Vec::new();
    let deployments =
        call(Api::<Deployment>::all(client.clone()).list(&ListParams::default())).await?;
    for d in deployments.items {
        let status = d.status.as_ref();
        out.extend(info(
            ScalableKind::Deployment,
            &d.metadata,
            d.spec.as_ref().and_then(|s| s.replicas),
            status.and_then(|s| s.replicas),
            status.and_then(|s| s.ready_replicas),
        ));
    }
    let sets = call(Api::<StatefulSet>::all(client.clone()).list(&ListParams::default())).await?;
    for s in sets.items {
        let status = s.status.as_ref();
        out.extend(info(
            ScalableKind::StatefulSet,
            &s.metadata,
            s.spec.as_ref().and_then(|x| x.replicas),
            status.map(|x| x.replicas),
            status.and_then(|x| x.ready_replicas),
        ));
    }
    out.sort_by(|a, b| a.workload.cmp(&b.workload));
    Ok(out)
}

/// One workload's info. The API omits a zero count from `status` (it is `omitempty`), so a
/// missing `status.replicas` or `readyReplicas` is zero: that is the documented meaning, not a
/// guess. An object without a name, namespace or version is left out: it cannot be bound to.
fn info(
    kind: ScalableKind,
    m: &kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
    spec: Option<i32>,
    status: Option<i32>,
    ready: Option<i32>,
) -> Option<WorkloadInfo> {
    let count = |n: Option<i32>| n.map_or(Some(0), |n| u32::try_from(n).ok());
    Some(WorkloadInfo {
        workload: WorkloadRef {
            kind,
            namespace: m.namespace.clone()?,
            name: m.name.clone()?,
        },
        resource_version: m.resource_version.clone().filter(|v| !v.is_empty())?,
        spec_replicas: spec.and_then(|n| u32::try_from(n).ok()),
        status_replicas: count(status)?,
        ready_replicas: count(ready)?,
        managed_by: managed_by(
            &m.labels.clone().unwrap_or_default(),
            &m.annotations.clone().unwrap_or_default(),
            None,
        ),
    })
}

/// HPAs, or why there are none to show.
pub(super) async fn hpas(client: &Client, context: &ContextId) -> ToolRead<Vec<HpaDetail>> {
    let shown = target(context, "HorizontalPodAutoscaler");
    match call(Api::<HorizontalPodAutoscaler>::all(client.clone()).list(&ListParams::default()))
        .await
    {
        Err(e) => ToolRead::NotReadable {
            reason: why(&e, &shown),
        },
        Ok(list) => match list
            .items
            .iter()
            .map(hpa::convert)
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(mut all) => {
                all.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
                ToolRead::Read(all)
            }
            Err(reason) => ToolRead::NotReadable { reason },
        },
    }
}

/// Pods that are `Pending` with `PodScheduled=False, reason Unschedulable`, each with the
/// workload its owner references lead to.
pub(super) async fn pending_pods(
    client: &Client,
    context: &ContextId,
) -> Result<Vec<PendingPod>, CallError> {
    let params = ListParams::default().fields("status.phase=Pending");
    let pods = call(Api::<Pod>::all(client.clone()).list(&params)).await?;
    let mut replica_sets: BTreeMap<(String, String), ReplicaSetRead> = BTreeMap::new();
    let mut out = Vec::new();
    for pod in &pods.items {
        let (Some(namespace), Some(name)) =
            (pod.metadata.namespace.clone(), pod.metadata.name.clone())
        else {
            continue;
        };
        let Some(c) = pod
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .and_then(|cs| cs.iter().find(|c| c.type_ == "PodScheduled"))
            .filter(|c| c.status == "False" && c.reason.as_deref() == Some("Unschedulable"))
        else {
            continue;
        };
        let owners = owner_links(pod.metadata.owner_references.as_ref());
        for o in owners
            .iter()
            .filter(|o| o.controller && o.kind == "ReplicaSet")
        {
            let key = (namespace.clone(), o.name.clone());
            if let std::collections::btree_map::Entry::Vacant(slot) = replica_sets.entry(key) {
                let read = match call(
                    Api::<ReplicaSet>::namespaced(client.clone(), &namespace).get_opt(&o.name),
                )
                .await
                {
                    Ok(Some(rs)) => {
                        ReplicaSetRead::Owners(owner_links(rs.metadata.owner_references.as_ref()))
                    }
                    Ok(None) => ReplicaSetRead::Unreadable("it no longer exists".to_owned()),
                    Err(e) => ReplicaSetRead::Unreadable(why(&e, &target(context, "ReplicaSet"))),
                };
                slot.insert(read);
            }
        }
        let Resolved { controller, path } = resolve(&namespace, &owners, |rs| {
            match replica_sets.get(&(namespace.clone(), rs.to_owned())) {
                Some(ReplicaSetRead::Owners(o)) => ReplicaSetRead::Owners(o.clone()),
                Some(ReplicaSetRead::Unreadable(w)) => ReplicaSetRead::Unreadable(w.clone()),
                None => ReplicaSetRead::Unreadable("it was not read".to_owned()),
            }
        });
        out.push(PendingPod {
            namespace,
            name,
            controller,
            controller_path: path,
            scheduled_reason: c.reason.clone().unwrap_or_default(),
            scheduled_message: c.message.clone().unwrap_or_default(),
        });
    }
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(out)
}

/// The `Nominated` and `FailedScheduling` events about the pending pods. Events expire (about
/// an hour): they are evidence, not fields.
pub(super) async fn pod_events(
    client: &Client,
    context: &ContextId,
    pending: &[PendingPod],
) -> ToolRead<Vec<PodEvent>> {
    if pending.is_empty() {
        return ToolRead::Read(Vec::new());
    }
    let wanted: BTreeSet<(&str, &str)> = pending
        .iter()
        .map(|p| (p.namespace.as_str(), p.name.as_str()))
        .collect();
    let shown = target(context, "Event");
    let mut out = Vec::new();
    for reason in ["Nominated", "FailedScheduling"] {
        let params =
            ListParams::default().fields(&format!("involvedObject.kind=Pod,reason={reason}"));
        let list = match call(Api::<Event>::all(client.clone()).list(&params)).await {
            Ok(l) => l,
            Err(e) => {
                return ToolRead::NotReadable {
                    reason: why(&e, &shown),
                };
            }
        };
        for e in list.items {
            let (Some(ns), Some(pod)) = (
                e.involved_object.namespace.clone(),
                e.involved_object.name.clone(),
            ) else {
                continue;
            };
            if !wanted.contains(&(ns.as_str(), pod.as_str())) {
                continue;
            }
            let at = e
                .last_timestamp
                .as_ref()
                .and_then(|t| system_time(t.0))
                .or_else(|| e.event_time.as_ref().and_then(|t| system_time(t.0)));
            out.push(PodEvent {
                namespace: ns,
                pod,
                reason: e.reason.clone().unwrap_or_default(),
                message: e.message.clone().unwrap_or_default(),
                reporting: e
                    .reporting_component
                    .clone()
                    .filter(|c| !c.is_empty())
                    .or_else(|| e.source.as_ref().and_then(|s| s.component.clone()))
                    .unwrap_or_default(),
                at,
            });
        }
    }
    ToolRead::Read(out)
}

/// Each node's do-not-disrupt mark.
pub(super) async fn node_marks(
    client: &Client,
    context: &ContextId,
) -> Result<Vec<NodeMark>, String> {
    let shown = target(context, "Node");
    let nodes = call(Api::<Node>::all(client.clone()).list(&ListParams::default()))
        .await
        .map_err(|e| why(&e, &shown))?;
    let mut out = Vec::new();
    for n in nodes.items {
        let (Some(node), Some(rv)) = (
            n.metadata.name.clone(),
            n.metadata
                .resource_version
                .clone()
                .filter(|v| !v.is_empty()),
        ) else {
            continue;
        };
        out.push(NodeMark {
            node,
            resource_version: rv,
            protection: Protection::of(&n.metadata.annotations.clone().unwrap_or_default()),
        });
    }
    out.sort_by(|a, b| a.node.cmp(&b.node));
    Ok(out)
}
