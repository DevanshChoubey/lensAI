//! Deployments and nodes of the demo contexts, modelled on the mock (`design/mock/index.html`
//! `DEPLOYS` and `NODES`). All data is fictional (rule E7); conditions are what the real
//! controllers would plausibly report, not recordings.

use super::fixture_epoch;
use kubecortex_core::{
    ConditionStatus, DeploymentCondition, DeploymentRow, DeploymentStrategy, NodeCondition,
    NodePressure, NodeReady, NodeRow, NodeTaint, RolloutState, TaintEffect,
};
use std::time::{Duration, SystemTime};

const MIN: Duration = Duration::from_mins(1);
const DAY: Duration = Duration::from_hours(24);

fn ago(age: Duration) -> Option<SystemTime> {
    fixture_epoch().checked_sub(age)
}

fn dcond(
    kind: &str,
    status: ConditionStatus,
    reason: &str,
    message: &str,
    age: Duration,
) -> DeploymentCondition {
    DeploymentCondition {
        kind: kind.to_owned(),
        status,
        reason: reason.to_owned(),
        message: message.to_owned(),
        last_transition: ago(age),
    }
}

/// A deployment with `(desired, ready, updated, available)` replicas; its conditions say what
/// state the rollout is in.
pub(crate) fn deployment(
    namespace: &str,
    name: &str,
    replicas: (u32, u32, u32, u32),
    image: &str,
    age: Duration,
    healthy: bool,
) -> DeploymentRow {
    let (desired, ready, updated, available) = replicas;
    let conditions = if healthy {
        vec![
            dcond(
                "Available",
                ConditionStatus::True,
                "MinimumReplicasAvailable",
                "Deployment has minimum availability.",
                age.min(DAY),
            ),
            dcond(
                "Progressing",
                ConditionStatus::True,
                "NewReplicaSetAvailable",
                "ReplicaSet has successfully progressed.",
                age.min(DAY),
            ),
        ]
    } else {
        let minutes = 8 * MIN;
        vec![
            dcond(
                "Available",
                if available == 0 {
                    ConditionStatus::False
                } else {
                    ConditionStatus::True
                },
                if available == 0 {
                    "MinimumReplicasUnavailable"
                } else {
                    "MinimumReplicasAvailable"
                },
                "",
                minutes,
            ),
            dcond(
                "Progressing",
                ConditionStatus::False,
                "ProgressDeadlineExceeded",
                "ReplicaSet has timed out progressing.",
                minutes,
            ),
        ]
    };
    DeploymentRow {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        desired,
        ready,
        updated,
        available,
        rollout: RolloutState::from_conditions(&conditions),
        paused: false,
        strategy: DeploymentStrategy::RollingUpdate {
            max_surge: "25%".to_owned(),
            max_unavailable: "25%".to_owned(),
        },
        images: vec![format!("registry.example.com/{image}")],
        conditions,
        created: ago(age),
    }
}

/// The staging-eu deployments, as in the mock. Where every pod is ready there are as many replicas
/// as this fixture's pod list has pods, not the mock's number, so a pane's list and its row agree.
pub(crate) fn deployments() -> Vec<DeploymentRow> {
    vec![
        deployment(
            "checkout",
            "cart-worker",
            (1, 1, 1, 1),
            "cart-worker:2.3.1",
            90 * DAY,
            true,
        ),
        deployment(
            "checkout",
            "checkout-api",
            (2, 2, 2, 2),
            "checkout-api:4.12.0",
            118 * DAY,
            true,
        ),
        deployment(
            "ingress",
            "edge-proxy",
            (1, 1, 1, 1),
            "edge-proxy:1.27.3",
            300 * DAY,
            true,
        ),
        deployment(
            "ledger-sync",
            "ledger-sync-api",
            (1, 0, 1, 0),
            "ledger-sync-api:1.9.0-rc2",
            8 * MIN,
            false,
        ),
        deployment(
            "monitoring",
            "metrics-relay",
            (1, 1, 1, 1),
            "metrics-relay:0.8.4",
            55 * DAY,
            true,
        ),
        deployment(
            "payments",
            "payments-gateway",
            (3, 1, 2, 1),
            "payments-gateway:7.0.0",
            240 * DAY,
            false,
        ),
    ]
}

fn ncond(
    kind: &str,
    status: ConditionStatus,
    reason: &str,
    message: &str,
    age: Duration,
) -> NodeCondition {
    NodeCondition {
        kind: kind.to_owned(),
        status,
        reason: reason.to_owned(),
        message: message.to_owned(),
        last_transition: ago(age),
    }
}

/// A node with the usual four conditions. `ready` decides the `Ready` condition; `pressures`
/// are the conditions that are `True`.
#[expect(
    clippy::too_many_arguments,
    reason = "a flat constructor for fictional demo nodes"
)]
pub(crate) fn node(
    name: &str,
    ready: NodeReady,
    cordoned: bool,
    version: &str,
    ip: &str,
    zone: &str,
    age: Duration,
    pressures: &[NodePressure],
) -> NodeRow {
    let (status, reason, message) = match ready {
        NodeReady::Ready => (
            ConditionStatus::True,
            "KubeletReady",
            "kubelet is posting ready status",
        ),
        NodeReady::NotReady => (
            ConditionStatus::False,
            "KubeletNotReady",
            "container runtime is down",
        ),
        NodeReady::Unknown => (
            ConditionStatus::Unknown,
            "NodeStatusUnknown",
            "Kubelet stopped posting node status.",
        ),
    };
    let mut conditions = vec![ncond("Ready", status, reason, message, 2 * MIN)];
    for pressure in NodePressure::ALL {
        let on = pressures.contains(&pressure);
        conditions.push(ncond(
            pressure.condition_kind(),
            if on {
                ConditionStatus::True
            } else {
                ConditionStatus::False
            },
            if on { "HasPressure" } else { "HasNoPressure" },
            "",
            age.min(DAY),
        ));
    }
    let mut taints = Vec::new();
    if ready == NodeReady::Unknown {
        taints.push(NodeTaint {
            key: "node.kubernetes.io/unreachable".to_owned(),
            value: String::new(),
            effect: TaintEffect::NoExecute,
        });
    }
    if cordoned {
        taints.push(NodeTaint {
            key: "node.kubernetes.io/unschedulable".to_owned(),
            value: String::new(),
            effect: TaintEffect::NoSchedule,
        });
    }
    NodeRow {
        name: name.to_owned(),
        ready: NodeReady::from_conditions(&conditions),
        roles: vec!["worker".to_owned()],
        unschedulable: cordoned,
        kubelet_version: Some(version.to_owned()),
        internal_ip: Some(ip.to_owned()),
        zone: Some(zone.to_owned()),
        allocatable_pods: Some(58),
        // 4 CPUs and 16 GiB per node: the mock's capacity panel says 12 cores and 48 GiB over
        // three ready nodes.
        allocatable_cpu_millis: Some(4_000),
        allocatable_memory_bytes: Some(16 * 1024 * 1024 * 1024),
        taints,
        pressures: NodePressure::active(&conditions),
        conditions,
        created: ago(age),
    }
}

/// The staging-eu nodes, as in the mock: two ready, one cordoned on an older kubelet, one
/// whose kubelet stopped posting status.
pub(crate) fn nodes() -> Vec<NodeRow> {
    let no_pressure = &[];
    vec![
        node(
            "ip-10-4-1-21.example.internal",
            NodeReady::Ready,
            false,
            "v1.34.2",
            "10.4.1.21",
            "eu-a",
            41 * DAY,
            no_pressure,
        ),
        node(
            "ip-10-4-2-57.example.internal",
            NodeReady::Ready,
            false,
            "v1.34.2",
            "10.4.2.57",
            "eu-b",
            41 * DAY,
            &[NodePressure::Memory],
        ),
        node(
            "ip-10-4-3-08.example.internal",
            NodeReady::Ready,
            true,
            "v1.34.1",
            "10.4.3.8",
            "eu-c",
            88 * DAY,
            no_pressure,
        ),
        node(
            "ip-10-4-1-90.example.internal",
            NodeReady::Unknown,
            false,
            "v1.34.2",
            "10.4.1.90",
            "eu-a",
            2 * DAY,
            no_pressure,
        ),
    ]
}
