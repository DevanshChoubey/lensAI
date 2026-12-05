//! Nodes as rows: readiness, scheduling, taints and conditions. Everything here is worked out in
//! `kubecortex-api` (rule C5); the UI only draws it.

use crate::{ConditionStatus, PodPhase, PodRow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// A node's readiness, from its `Ready` condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeReady {
    /// `Ready` is `True`.
    Ready,
    /// `Ready` is `False`: the kubelet reports the node unhealthy.
    NotReady,
    /// `Ready` is `Unknown` (the node controller lost contact with the kubelet) or the node
    /// reports no `Ready` condition at all.
    Unknown,
}

/// A node condition that signals trouble when `True`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NodePressure {
    /// `MemoryPressure`.
    Memory,
    /// `DiskPressure`.
    Disk,
    /// `PIDPressure`.
    Pid,
    /// `NetworkUnavailable` (the condition's `True` means trouble, like the others).
    NetworkUnavailable,
}

impl NodePressure {
    /// The condition type this pressure is read from, for example `MemoryPressure`.
    pub fn condition_kind(self) -> &'static str {
        match self {
            Self::Memory => "MemoryPressure",
            Self::Disk => "DiskPressure",
            Self::Pid => "PIDPressure",
            Self::NetworkUnavailable => "NetworkUnavailable",
        }
    }

    /// Every pressure, in display order.
    pub const ALL: [Self; 4] = [
        Self::Memory,
        Self::Disk,
        Self::Pid,
        Self::NetworkUnavailable,
    ];
}

/// One entry of a node's `status.conditions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCondition {
    /// The condition type, for example `Ready` or `DiskPressure`.
    pub kind: String,
    /// Its status.
    pub status: ConditionStatus,
    /// The machine-readable reason, empty when the server sent none.
    pub reason: String,
    /// The human-readable message, empty when the server sent none.
    pub message: String,
    /// `lastTransitionTime`, when the server sent one.
    pub last_transition: Option<SystemTime>,
}

/// A taint's effect. Open Kubernetes string, so it keeps `Other` (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaintEffect {
    /// `NoSchedule`.
    NoSchedule,
    /// `PreferNoSchedule`.
    PreferNoSchedule,
    /// `NoExecute`.
    NoExecute,
    /// Any other value the server sent, kept as written.
    Other(String),
}

/// One entry of `spec.taints`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeTaint {
    /// The taint key.
    pub key: String,
    /// The taint value; empty for a valueless taint.
    pub value: String,
    /// What the taint does.
    pub effect: TaintEffect,
}

/// One row of the Nodes list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRow {
    /// The node name.
    pub name: String,
    /// Readiness, from the `Ready` condition (see [`NodeReady::from_conditions`]).
    pub ready: NodeReady,
    /// Roles from `node-role.kubernetes.io/<role>` labels, sorted. Empty means none (kubectl
    /// prints `<none>`).
    pub roles: Vec<String>,
    /// `spec.unschedulable`: the node is cordoned (kubectl prints `SchedulingDisabled`).
    pub unschedulable: bool,
    /// `status.nodeInfo.kubeletVersion`, as written (for example `v1.34.2`). `None` until the
    /// kubelet has reported `status.nodeInfo`.
    pub kubelet_version: Option<String>,
    /// The `InternalIP` address, when the node has one.
    pub internal_ip: Option<String>,
    /// `topology.kubernetes.io/zone` label, when set.
    pub zone: Option<String>,
    /// `status.allocatable.pods`: how many pods the kubelet will run. `None` until the kubelet
    /// has reported allocatable.
    pub allocatable_pods: Option<u32>,
    /// `status.allocatable.cpu` in millicores, rounded up. `None` until the kubelet has reported
    /// allocatable.
    pub allocatable_cpu_millis: Option<u64>,
    /// `status.allocatable.memory` in bytes, rounded up. `None` until the kubelet has reported
    /// allocatable.
    pub allocatable_memory_bytes: Option<u64>,
    /// Every entry of `spec.taints`, in server order, including the one Kubernetes adds when a
    /// node is cordoned.
    pub taints: Vec<NodeTaint>,
    /// The pressures whose condition is `True` right now, in [`NodePressure::ALL`] order (see
    /// [`NodePressure::active`]).
    pub pressures: Vec<NodePressure>,
    /// `status.conditions`, in the order the server sent them.
    pub conditions: Vec<NodeCondition>,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
}

impl NodeReady {
    /// Reads readiness from the `Ready` condition: `True` is ready, `False` is not ready, and
    /// `Unknown`, any other status or no condition at all is [`NodeReady::Unknown`].
    pub fn from_conditions(conditions: &[NodeCondition]) -> Self {
        match conditions
            .iter()
            .find(|c| c.kind == "Ready")
            .map(|c| &c.status)
        {
            Some(ConditionStatus::True) => Self::Ready,
            Some(ConditionStatus::False) => Self::NotReady,
            Some(ConditionStatus::Unknown | ConditionStatus::Other(_)) | None => Self::Unknown,
        }
    }
}

impl NodePressure {
    /// The pressures whose condition is `True` in `conditions`, in [`NodePressure::ALL`] order.
    /// A missing condition is not a pressure: it says nothing.
    pub fn active(conditions: &[NodeCondition]) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|p| {
                conditions
                    .iter()
                    .any(|c| c.kind == p.condition_kind() && c.status == ConditionStatus::True)
            })
            .collect()
    }
}

/// How many pods each node runs, from a pod list that covers every namespace (rule C5: the UI
/// never counts). Terminated pods (`Succeeded`, `Failed`) are left out, as `kubectl describe
/// node` leaves them out of "Non-terminated Pods". Pods not yet on a node are not counted.
pub fn pods_per_node(pods: &[PodRow]) -> BTreeMap<String, u32> {
    let mut counts = BTreeMap::new();
    for pod in pods {
        let terminated = match pod.phase {
            PodPhase::Succeeded | PodPhase::Failed => true,
            PodPhase::Pending | PodPhase::Running | PodPhase::Unknown | PodPhase::Other(_) => false,
        };
        if let (false, Some(node)) = (terminated, &pod.node) {
            let n: &mut u32 = counts.entry(node.clone()).or_insert(0);
            *n = n.saturating_add(1);
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pod_on(node: Option<&str>, phase: PodPhase) -> PodRow {
        PodRow {
            namespace: "a".to_owned(),
            name: "p".to_owned(),
            phase,
            status: String::new(),
            ready: crate::ReadyCount { ready: 0, total: 1 },
            restarts: 0,
            node: node.map(str::to_owned),
            created: None,
        }
    }

    #[test]
    fn pods_per_node_skips_terminated_and_unscheduled_pods() {
        // provenance: derived by hand from the rule in the doc comment (kubectl describe node
        // counts non-terminated pods; read 2026-11-29, unconfirmed against kubectl source).
        // node-a: Running + Pending = 2; node-b: Running = 1; Succeeded, Failed and the
        // unscheduled Pending pod add nothing.
        let pods = [
            pod_on(Some("node-a"), PodPhase::Running),
            pod_on(Some("node-a"), PodPhase::Pending),
            pod_on(Some("node-b"), PodPhase::Running),
            pod_on(Some("node-b"), PodPhase::Succeeded),
            pod_on(Some("node-b"), PodPhase::Failed),
            pod_on(None, PodPhase::Pending),
        ];
        let counts = pods_per_node(&pods);
        assert_eq!(counts.get("node-a"), Some(&2));
        assert_eq!(counts.get("node-b"), Some(&1));
        assert_eq!(counts.len(), 2);
    }

    fn cond(kind: &str, status: ConditionStatus) -> NodeCondition {
        NodeCondition {
            kind: kind.to_owned(),
            status,
            reason: String::new(),
            message: String::new(),
            last_transition: None,
        }
    }

    // provenance for the cases below: `pending`. Derived from the Kubernetes docs, "Nodes >
    // Condition" (https://kubernetes.io/docs/concepts/architecture/nodes/#condition): Ready is
    // True / False / Unknown (the node controller has not heard from the node within the grace
    // period), and the pressure conditions are True when there is pressure. The page was
    // fetched 2026-11-29 but the excerpt did not reach that section: unconfirmed.
    #[test]
    fn ready_follows_the_ready_condition() {
        let ready = |s| NodeReady::from_conditions(&[cond("Ready", s)]);
        assert_eq!(ready(ConditionStatus::True), NodeReady::Ready);
        assert_eq!(ready(ConditionStatus::False), NodeReady::NotReady);
        assert_eq!(ready(ConditionStatus::Unknown), NodeReady::Unknown);
        assert_eq!(
            ready(ConditionStatus::Other("Maybe".to_owned())),
            NodeReady::Unknown
        );
    }

    #[test]
    fn no_ready_condition_is_unknown_not_ready() {
        // derived from rule A1: a missing condition never reads as healthy.
        assert_eq!(NodeReady::from_conditions(&[]), NodeReady::Unknown);
        let only_disk = [cond("DiskPressure", ConditionStatus::False)];
        assert_eq!(NodeReady::from_conditions(&only_disk), NodeReady::Unknown);
    }

    #[test]
    fn only_true_pressure_conditions_count() {
        let conditions = [
            cond("Ready", ConditionStatus::True),
            cond("PIDPressure", ConditionStatus::True),
            cond("DiskPressure", ConditionStatus::False),
            cond("MemoryPressure", ConditionStatus::Unknown),
            cond("NetworkUnavailable", ConditionStatus::True),
        ];
        assert_eq!(
            NodePressure::active(&conditions),
            [NodePressure::Pid, NodePressure::NetworkUnavailable]
        );
        assert_eq!(NodePressure::active(&[]).len(), 0);
    }

    #[test]
    fn pressure_names_are_the_condition_types() {
        assert_eq!(NodePressure::Memory.condition_kind(), "MemoryPressure");
        assert_eq!(NodePressure::Disk.condition_kind(), "DiskPressure");
        assert_eq!(NodePressure::Pid.condition_kind(), "PIDPressure");
        assert_eq!(
            NodePressure::NetworkUnavailable.condition_kind(),
            "NetworkUnavailable"
        );
    }
}
