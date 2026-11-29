//! What the backend reads for the scaling views (Wave 11): one value that the pure functions in
//! `chain`, `home` and `actions` turn into the chain, the home rows and the confirmations. The
//! backend only reads and parses; every link and every word is decided here (rules A1, C5).

use super::common::{ToolRead, WorkloadRef};
use super::hpa::HpaDetail;
use super::karpenter::{NodeClaim, NodePool, Protection};
use super::keda::{AuthKind, ScaledObject, TriggerAuth};
use super::vpa::VpaDetail;
use crate::operators::ManagedBy;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One workload that a scaler can target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadInfo {
    /// Which workload.
    pub workload: WorkloadRef,
    /// The version a pin binds to.
    pub resource_version: String,
    /// `spec.replicas`.
    pub spec_replicas: Option<u32>,
    /// `status.replicas`.
    pub status_replicas: u32,
    /// `status.readyReplicas`.
    pub ready_replicas: u32,
    /// Who manages it (labels and annotations).
    pub managed_by: ManagedBy,
}

/// A pod that is `Pending` and unschedulable, with the scheduler's words, and the workload it
/// belongs to when `ownerReferences` give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPod {
    /// Namespace.
    pub namespace: String,
    /// Name.
    pub name: String,
    /// The workload at the end of the owner chain, when it resolved.
    pub controller: Option<WorkloadRef>,
    /// The owner path walked, for example `Pod to ReplicaSet orders-6d5 to Deployment`; or why
    /// the chain did not resolve.
    pub controller_path: String,
    /// `PodScheduled` condition reason, verbatim.
    pub scheduled_reason: String,
    /// `PodScheduled` condition message, verbatim.
    pub scheduled_message: String,
}

/// One Event about a pod, as read (events expire; they are evidence, not fields).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodEvent {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod's name (`involvedObject.name`, kind `Pod`).
    pub pod: String,
    /// `reason`.
    pub reason: String,
    /// `message`.
    pub message: String,
    /// The reporting component (`reportingComponent` or `source.component`).
    pub reporting: String,
    /// When it last happened.
    pub at: Option<SystemTime>,
}

/// One node's do-not-disrupt mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeMark {
    /// The node.
    pub node: String,
    /// The version a protect or unprotect binds to.
    pub resource_version: String,
    /// The mark.
    pub protection: Protection,
}

/// KEDA objects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KedaInputs {
    /// `ScaledObjects`.
    pub scaled_objects: Vec<ScaledObject>,
    /// `TriggerAuthentications` and `ClusterTriggerAuthentications`.
    pub auths: Vec<TriggerAuth>,
}

impl KedaInputs {
    /// The `(namespace, ScaledObject, trigger type)` triples whose `authenticationRef` names
    /// `auth` (a namespaced one only from its own namespace), from the field, never the name
    /// alone.
    pub fn used_by(&self, auth: &TriggerAuth) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for so in &self.scaled_objects {
            for t in &so.triggers {
                let Some(r) = &t.auth else { continue };
                let same_kind = match (&r.kind, auth.kind) {
                    (crate::Known::Value(k), kind) => *k == kind,
                    (crate::Known::Unsupported { .. }, _) => false,
                };
                let in_scope = match auth.kind {
                    AuthKind::TriggerAuthentication => {
                        auth.namespace.as_deref() == Some(so.namespace.as_str())
                    }
                    AuthKind::ClusterTriggerAuthentication => true,
                };
                if same_kind && in_scope && r.name == auth.name {
                    out.push((so.namespace.clone(), so.name.clone(), t.kind.clone()));
                }
            }
        }
        out
    }
}

/// Karpenter objects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KarpenterInputs {
    /// `NodePools`.
    pub pools: Vec<NodePool>,
    /// `NodeClaims`.
    pub claims: Vec<NodeClaim>,
    /// The do-not-disrupt mark of every node.
    pub nodes: Vec<NodeMark>,
}

/// Everything the scaling views need, each tool's data or why there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScalingInputs {
    /// Workloads.
    pub workloads: Vec<WorkloadInfo>,
    /// HPAs (`autoscaling/v2`, built in).
    pub hpas: ToolRead<Vec<HpaDetail>>,
    /// VPAs.
    pub vpas: ToolRead<Vec<VpaDetail>>,
    /// KEDA.
    pub keda: ToolRead<KedaInputs>,
    /// Karpenter.
    pub karpenter: ToolRead<KarpenterInputs>,
    /// Pods that are Pending and unschedulable.
    pub pending: Vec<PendingPod>,
    /// Events about those pods, `Nominated` and `FailedScheduling` among them.
    pub events: ToolRead<Vec<PodEvent>>,
}
