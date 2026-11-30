//! The scaling chain of one workload (Wave 11, 11a and 11b): `ScaledObject`, HPA, workload,
//! pending pods, `NodeClaim`, `NodePool`. Each link names the field (or event) it came from; a link
//! that cannot be established says why. Objects are never linked by name alone (rule A1).

use super::common::{ToolRead, WorkloadRef};
use super::inputs::{PendingPod, PodEvent, ScalingInputs};
use super::karpenter::NODEPOOL_LABEL;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// A stage of the chain, in drawing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ChainStage {
    /// KEDA `ScaledObject`.
    ScaledObject,
    /// `HorizontalPodAutoscaler`.
    Hpa,
    /// The workload.
    Workload,
    /// Its pending pods.
    PendingPods,
    /// Karpenter `NodeClaim`.
    NodeClaim,
    /// Karpenter `NodePool`.
    NodePool,
}

/// One object on the chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainItem {
    /// The namespace; `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
}

/// What a stage holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodePresence {
    /// These objects.
    Found {
        /// The objects.
        items: Vec<ChainItem>,
    },
    /// The kind cannot be read here (forbidden, unreadable, unsupported version).
    NotReadable {
        /// Why.
        reason: String,
    },
    /// The kind's CRD is not installed.
    NotInstalled {
        /// Why, naming the CRD.
        reason: String,
    },
    /// Nothing of this kind belongs to the workload.
    Nothing {
        /// Why that is the answer.
        reason: String,
    },
}

/// What evidence a link rests on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkEvidence {
    /// Object fields, each as `kind.path`, for example `HPA spec.scaleTargetRef`.
    Fields(Vec<String>),
    /// An event, not a field: it may have expired, and it is shown as such.
    Event {
        /// The event's reason (`Nominated`).
        reason: String,
        /// The reporting component.
        reporting: String,
        /// When it last happened.
        at: Option<SystemTime>,
    },
}

/// A link between two stages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkState {
    /// Established by evidence. `unlinked` lists objects of the earlier stage the evidence did
    /// not reach.
    Established {
        /// The evidence.
        evidence: LinkEvidence,
        /// Earlier-stage objects (`namespace/name`) that were not linked.
        unlinked: Vec<String>,
    },
    /// The link could not be established.
    NotEstablished {
        /// Why.
        reason: String,
    },
    /// There is nothing to link (a side is absent or not installed).
    NotApplicable {
        /// Why.
        reason: String,
    },
}

/// One stage with what it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainNode {
    /// The stage.
    pub stage: ChainStage,
    /// What it holds.
    pub presence: NodePresence,
}

/// The chain: six stages and the five links between them (`links[i]` joins `nodes[i]` and
/// `nodes[i + 1]`), plus the VPAs that target the workload and the `NodePools` at a limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScalingChain {
    /// The workload.
    pub workload: WorkloadRef,
    /// The six stages, in order.
    pub nodes: Vec<ChainNode>,
    /// The five links.
    pub links: Vec<LinkState>,
    /// VPAs whose `spec.targetRef` names the workload.
    pub vpas: NodePresence,
    /// `NodePools` at a limit, as `pool: resource used of limit`: a fact about the cluster, not a
    /// link to this workload.
    pub pools_at_limit: Vec<String>,
}

fn item(namespace: &str, name: &str) -> ChainItem {
    ChainItem {
        namespace: Some(namespace.to_owned()),
        name: name.to_owned(),
    }
}

fn read_problem<T>(r: &ToolRead<T>) -> NodePresence {
    match r {
        ToolRead::NotInstalled { .. } => NodePresence::NotInstalled {
            reason: r.why_not().unwrap_or_default(),
        },
        ToolRead::Read(_) | ToolRead::NotReadable { .. } | ToolRead::UnsupportedVersion { .. } => {
            NodePresence::NotReadable {
                reason: r.why_not().unwrap_or_default(),
            }
        }
    }
}

struct Autoscalers {
    scaled_objects: NodePresence,
    hpas: NodePresence,
    so_to_hpa: LinkState,
    hpa_to_workload: LinkState,
}

fn autoscalers(inputs: &ScalingInputs, w: &WorkloadRef) -> Autoscalers {
    let hpas: Vec<_> = match &inputs.hpas {
        ToolRead::Read(all) => all
            .iter()
            .filter(|h| h.target.points_at(&h.namespace, w))
            .collect(),
        problem @ (ToolRead::NotInstalled { .. }
        | ToolRead::NotReadable { .. }
        | ToolRead::UnsupportedVersion { .. }) => {
            return unread_hpas(problem);
        }
    };
    let hpa_presence = if hpas.is_empty() {
        NodePresence::Nothing {
            reason: "no HPA spec.scaleTargetRef points at this workload".to_owned(),
        }
    } else {
        NodePresence::Found {
            items: hpas.iter().map(|h| item(&h.namespace, &h.name)).collect(),
        }
    };
    let hpa_to_workload = if hpas.is_empty() {
        LinkState::NotApplicable {
            reason: "no HPA".to_owned(),
        }
    } else {
        LinkState::Established {
            evidence: LinkEvidence::Fields(vec!["HPA spec.scaleTargetRef".to_owned()]),
            unlinked: vec![],
        }
    };
    let owners: Vec<_> = hpas
        .iter()
        .filter_map(|h| h.scaled_object_owner().map(|o| (*h, o)))
        .collect();
    let keda = inputs.keda.value();
    let targeting: Vec<_> = keda.map_or_default(|k| {
        k.scaled_objects
            .iter()
            .filter(|s| s.target.points_at(&s.namespace, w))
            .collect()
    });
    let (scaled_objects, so_to_hpa) = match (&inputs.keda, keda) {
        (_, Some(k)) => keda_nodes(k, &hpas, &owners, &targeting),
        (problem, None) if !owners.is_empty() => {
            let reason = format!(
                "the HPA's ownerReference names ScaledObject {} but ScaledObjects cannot be read: {}",
                owners.first().map_or("", |(_, o)| o.name.as_str()),
                problem.why_not().unwrap_or_default()
            );
            (read_problem(problem), LinkState::NotEstablished { reason })
        }
        (problem, None) => (
            read_problem(problem),
            LinkState::NotApplicable {
                reason: problem.why_not().unwrap_or_default(),
            },
        ),
    };
    Autoscalers {
        scaled_objects,
        hpas: hpa_presence,
        so_to_hpa,
        hpa_to_workload,
    }
}

fn unread_hpas<T>(problem: &ToolRead<T>) -> Autoscalers {
    let reason = problem.why_not().unwrap_or_default();
    Autoscalers {
        scaled_objects: NodePresence::NotReadable {
            reason: format!(
                "HPAs cannot be read, so which ScaledObject owns one is unknown: {reason}"
            ),
        },
        hpas: read_problem(problem),
        so_to_hpa: LinkState::NotEstablished {
            reason: format!("HPAs cannot be read: {reason}"),
        },
        hpa_to_workload: LinkState::NotEstablished {
            reason: format!(
                "HPAs cannot be read, so no HPA can be linked to the workload: {reason}"
            ),
        },
    }
}

fn keda_nodes(
    keda: &super::inputs::KedaInputs,
    hpas: &[&super::hpa::HpaDetail],
    owners: &[(&super::hpa::HpaDetail, &super::common::OwnerLink)],
    targeting: &[&super::keda::ScaledObject],
) -> (NodePresence, LinkState) {
    let mut items: Vec<ChainItem> = targeting
        .iter()
        .map(|s| item(&s.namespace, &s.name))
        .collect();
    let mut fields = Vec::new();
    let mut broken = Vec::new();
    for (h, o) in owners {
        let owner = keda
            .scaled_objects
            .iter()
            .find(|s| s.namespace == h.namespace && s.name == o.name);
        match owner {
            None => broken.push(format!(
                "HPA {} names ScaledObject {} as its owner but no such ScaledObject was found",
                h.name, o.name
            )),
            Some(s) => {
                if !items.iter().any(|i| i.name == s.name) {
                    items.push(item(&s.namespace, &s.name));
                }
                fields.push("HPA metadata.ownerReferences (ScaledObject)".to_owned());
                if s.hpa_name.as_deref() == Some(h.name.as_str()) {
                    fields.push("ScaledObject status.hpaName".to_owned());
                }
            }
        }
    }
    for s in targeting {
        let named = hpas
            .iter()
            .any(|h| h.namespace == s.namespace && s.hpa_name.as_deref() == Some(h.name.as_str()));
        if named {
            fields.push("ScaledObject status.hpaName".to_owned());
        }
    }
    fields.sort();
    fields.dedup();
    let presence = if items.is_empty() {
        NodePresence::Nothing {
            reason: "no ScaledObject spec.scaleTargetRef points at this workload and no HPA is owned by one"
                .to_owned(),
        }
    } else {
        NodePresence::Found { items }
    };
    let state = if let Some(reason) = broken.into_iter().next() {
        LinkState::NotEstablished { reason }
    } else if !fields.is_empty() {
        LinkState::Established {
            evidence: LinkEvidence::Fields(fields),
            unlinked: vec![],
        }
    } else if !targeting.is_empty() {
        LinkState::NotEstablished {
            reason: format!(
                "ScaledObject {} reports no status.hpaName naming an HPA of this workload, and no \
                 HPA has an ownerReference to it. Names are not used to link objects.",
                targeting.first().map_or("", |s| s.name.as_str())
            ),
        }
    } else {
        LinkState::NotApplicable {
            reason: "no ScaledObject".to_owned(),
        }
    };
    (presence, state)
}

fn nominated<'a>(events: &'a [PodEvent], pod: &PendingPod) -> Option<(&'a PodEvent, String)> {
    events
        .iter()
        .filter(|e| {
            e.reason == "Nominated"
                && e.reporting == "karpenter"
                && e.namespace == pod.namespace
                && e.pod == pod.name
        })
        .filter_map(|e| nodeclaim_in(&e.message).map(|n| (e, n)))
        .max_by_key(|(e, _)| e.at)
}

/// The `NodeClaim` name in a `Nominated` event message: `Pod should schedule on: nodeclaim/<name>`
/// (Karpenter's nomination event; the format is pending verification against observed output).
pub(crate) fn nodeclaim_in(message: &str) -> Option<String> {
    let rest = message.strip_prefix("Pod should schedule on:")?;
    rest.split(|c: char| c == ',' || c.is_whitespace())
        .find_map(|part| part.strip_prefix("nodeclaim/"))
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
}

fn pods_to_claims(inputs: &ScalingInputs, pods: &[&PendingPod]) -> (NodePresence, LinkState) {
    let claims = match &inputs.karpenter {
        ToolRead::Read(k) => k,
        problem @ (ToolRead::NotInstalled { .. }
        | ToolRead::NotReadable { .. }
        | ToolRead::UnsupportedVersion { .. }) => {
            let reason = problem.why_not().unwrap_or_default();
            let link = if problem.is_not_installed() {
                LinkState::NotApplicable {
                    reason: format!(
                        "Karpenter is not installed, so no node is being provisioned for these pods that this app can see: {reason}"
                    ),
                }
            } else {
                LinkState::NotEstablished {
                    reason: format!("Karpenter cannot be read: {reason}"),
                }
            };
            return (read_problem(problem), link);
        }
    };
    if pods.is_empty() {
        return (
            NodePresence::Nothing {
                reason: "no pod of this workload is pending".to_owned(),
            },
            LinkState::NotApplicable {
                reason: "no pending pods".to_owned(),
            },
        );
    }
    let events = match &inputs.events {
        ToolRead::Read(e) => e.as_slice(),
        ToolRead::NotInstalled { .. }
        | ToolRead::NotReadable { .. }
        | ToolRead::UnsupportedVersion { .. } => &[],
    };
    let mut found: Vec<(String, Option<SystemTime>)> = Vec::new();
    let mut unlinked = Vec::new();
    for p in pods {
        match nominated(events, p) {
            Some((e, name)) if claims.claims.iter().any(|c| c.name == name) => {
                found.push((name, e.at));
            }
            Some(_) | None => unlinked.push(format!("{}/{}", p.namespace, p.name)),
        }
    }
    let mut names: Vec<String> = found.iter().map(|(n, _)| n.clone()).collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        let reason = no_claim_reason(events, pods);
        return (
            NodePresence::Nothing {
                reason: "no NodeClaim linked to a pending pod".to_owned(),
            },
            LinkState::NotEstablished { reason },
        );
    }
    let at = found.iter().filter_map(|(_, at)| *at).max();
    (
        NodePresence::Found {
            items: names
                .into_iter()
                .map(|n| ChainItem {
                    namespace: None,
                    name: n,
                })
                .collect(),
        },
        LinkState::Established {
            evidence: LinkEvidence::Event {
                reason: "Nominated".to_owned(),
                reporting: "karpenter".to_owned(),
                at,
            },
            unlinked,
        },
    )
}

fn claims_to_pools(inputs: &ScalingInputs, claims: &NodePresence) -> (NodePresence, LinkState) {
    let NodePresence::Found { items } = claims else {
        return (
            NodePresence::Nothing {
                reason: "no NodeClaim to follow".to_owned(),
            },
            LinkState::NotApplicable {
                reason: "no NodeClaim".to_owned(),
            },
        );
    };
    let Some(k) = inputs.karpenter.value() else {
        return (
            read_problem(&inputs.karpenter),
            LinkState::NotApplicable {
                reason: inputs.karpenter.why_not().unwrap_or_default(),
            },
        );
    };
    let (mut pools, mut fields, unlinked) = pool_of_each(k, items);
    pools.sort();
    pools.dedup();
    fields.sort();
    fields.dedup();
    if pools.is_empty() {
        return (
            NodePresence::Nothing {
                reason: "no NodePool linked to a NodeClaim".to_owned(),
            },
            LinkState::NotEstablished {
                reason: format!(
                    "the NodeClaim names no NodePool that was found: {}",
                    unlinked.join("; ")
                ),
            },
        );
    }
    (
        NodePresence::Found {
            items: pools
                .into_iter()
                .map(|n| ChainItem {
                    namespace: None,
                    name: n,
                })
                .collect(),
        },
        LinkState::Established {
            evidence: LinkEvidence::Fields(fields),
            unlinked,
        },
    )
}

fn vpas_for(inputs: &ScalingInputs, w: &WorkloadRef) -> NodePresence {
    match &inputs.vpas {
        ToolRead::Read(all) => {
            let items: Vec<ChainItem> = all
                .iter()
                .filter(|v| v.target.points_at(&v.namespace, w))
                .map(|v| item(&v.namespace, &v.name))
                .collect();
            if items.is_empty() {
                NodePresence::Nothing {
                    reason: "no VPA spec.targetRef points at this workload".to_owned(),
                }
            } else {
                NodePresence::Found { items }
            }
        }
        problem @ (ToolRead::NotInstalled { .. }
        | ToolRead::NotReadable { .. }
        | ToolRead::UnsupportedVersion { .. }) => read_problem(problem),
    }
}

/// `NodePools` at a limit, as text, from `status.resources` against `spec.limits`.
pub(crate) fn pools_at_limit(inputs: &ScalingInputs) -> Vec<String> {
    let Some(k) = inputs.karpenter.value() else {
        return vec![];
    };
    let mut out = Vec::new();
    for p in &k.pools {
        for l in p.at_limit() {
            let used = l.used.map_or_default(super::common::Amount::display);
            out.push(format!(
                "{}: {} {} of {}",
                p.name,
                l.resource,
                used,
                l.limit.display()
            ));
        }
    }
    out
}

/// Builds the chain of `w` from what was read.
pub fn scaling_chain(inputs: &ScalingInputs, w: &WorkloadRef) -> ScalingChain {
    let a = autoscalers(inputs, w);
    let known = inputs.workloads.iter().any(|i| &i.workload == w);
    let workload = if known {
        NodePresence::Found {
            items: vec![item(&w.namespace, &w.name)],
        }
    } else {
        NodePresence::Nothing {
            reason: format!(
                "{} {} was not found among the workloads read",
                w.kind.kind_name(),
                w.name
            ),
        }
    };
    let pods: Vec<&PendingPod> = inputs
        .pending
        .iter()
        .filter(|p| p.controller.as_ref() == Some(w))
        .collect();
    let pods_node = if pods.is_empty() {
        NodePresence::Nothing {
            reason: "no pod of this workload is pending".to_owned(),
        }
    } else {
        NodePresence::Found {
            items: pods.iter().map(|p| item(&p.namespace, &p.name)).collect(),
        }
    };
    let workload_to_pods = match pods.first() {
        Some(p) => LinkState::Established {
            evidence: LinkEvidence::Fields(vec![format!("ownerReferences: {}", p.controller_path)]),
            unlinked: vec![],
        },
        None => LinkState::NotApplicable {
            reason: "no pending pods".to_owned(),
        },
    };
    let (claims, pods_to_claims_link) = pods_to_claims(inputs, &pods);
    let (pools, claims_to_pools_link) = claims_to_pools(inputs, &claims);
    ScalingChain {
        workload: w.clone(),
        nodes: vec![
            ChainNode {
                stage: ChainStage::ScaledObject,
                presence: a.scaled_objects,
            },
            ChainNode {
                stage: ChainStage::Hpa,
                presence: a.hpas,
            },
            ChainNode {
                stage: ChainStage::Workload,
                presence: workload,
            },
            ChainNode {
                stage: ChainStage::PendingPods,
                presence: pods_node,
            },
            ChainNode {
                stage: ChainStage::NodeClaim,
                presence: claims,
            },
            ChainNode {
                stage: ChainStage::NodePool,
                presence: pools,
            },
        ],
        links: vec![
            a.so_to_hpa,
            a.hpa_to_workload,
            workload_to_pods,
            pods_to_claims_link,
            claims_to_pools_link,
        ],
        vpas: vpas_for(inputs, w),
        pools_at_limit: pools_at_limit(inputs),
    }
}

/// Why no `NodeClaim` is linked, quoting Karpenter's own `FailedScheduling` event when there is one.
fn no_claim_reason(events: &[PodEvent], pods: &[&PendingPod]) -> String {
    let says = pods.iter().find_map(|p| {
        events.iter().find(|e| {
            e.reason == "FailedScheduling"
                && e.reporting == "karpenter"
                && e.namespace == p.namespace
                && e.pod == p.name
        })
    });
    let mut reason = "no Nominated event from Karpenter names a NodeClaim for these pods (events are kept only about an hour), and no NodeClaim field names a pending pod".to_owned();
    if let Some(e) = says {
        reason = format!(
            "{reason}; Karpenter's FailedScheduling event says {:?}",
            e.message
        );
    }
    reason
}

/// Each claim's pool: `(pools, the field each came from, claims that could not be linked)`.
fn pool_of_each(
    k: &super::inputs::KarpenterInputs,
    items: &[ChainItem],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut pools = Vec::new();
    let mut fields = Vec::new();
    let mut unlinked = Vec::new();
    for i in items {
        let Some(c) = k.claims.iter().find(|c| c.name == i.name) else {
            unlinked.push(i.name.clone());
            continue;
        };
        let owner = c
            .owners
            .iter()
            .find(|o| o.kind == "NodePool")
            .map(|o| o.name.clone());
        let source = match (&owner, &c.nodepool_label) {
            (Some(a), Some(b)) if a != b => {
                unlinked.push(format!(
                    "{}: ownerReference names NodePool {a} but label {NODEPOOL_LABEL} says {b}",
                    c.name
                ));
                continue;
            }
            (Some(a), _) => Some((a.clone(), "NodeClaim metadata.ownerReferences (NodePool)")),
            (None, Some(b)) => Some((b.clone(), "NodeClaim label karpenter.sh/nodepool")),
            (None, None) => None,
        };
        match source {
            Some((pool, field)) if k.pools.iter().any(|p| p.name == pool) => {
                pools.push(pool);
                fields.push(field.to_owned());
            }
            Some((pool, _)) => unlinked.push(format!("{}: NodePool {pool} was not found", c.name)),
            None => unlinked.push(format!("{}: no NodePool owner or label", c.name)),
        }
    }
    (pools, fields, unlinked)
}
