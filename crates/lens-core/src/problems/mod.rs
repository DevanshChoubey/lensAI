//! Problems: the list of things that are failing or stuck, worked out here from list rows so the
//! UI never derives cluster state (rule C5). A pure function: same input, same output (rule A7).
//!
//! Only what the lists and events the engine holds can show is reported. A problem the lists
//! cannot show is not a "no problem": the caller says which inputs were missing (rule A1).

use crate::{
    ConditionStatus, ContextId, DeploymentRow, EventRow, EventType, Freshness, NodePressure,
    NodeReady, NodeRow, ObjectRef, PodPhase, PodRow, ResourceKind,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// How long a pod may sit unscheduled before it counts as a problem when the scheduler has
/// said nothing. A product choice, not a Kubernetes fact: passed in, never read from a global.
pub const PENDING_GRACE: Duration = Duration::from_mins(5);

/// How bad a problem is. Ordered worst first, so an ascending sort lists the worst at the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    /// Something is broken now (a crash loop, a node down, replicas that cannot be created).
    Failing,
    /// Something is not progressing or is degraded (unschedulable, stalled rollout, pressure).
    Stuck,
}

/// What is wrong. Closed (rule A3): a new kind must fail to compile until every match handles it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ProblemKind {
    /// A pod's status is `CrashLoopBackOff`.
    CrashLoop,
    /// A pod's status is `ImagePullBackOff` or `ErrImagePull`.
    ImagePull,
    /// A pod is not scheduled onto any node.
    Pending {
        /// The scheduler's own `FailedScheduling` message, verbatim, when an event still holds
        /// it; `None` when there is none (events expire).
        reason: Option<String>,
    },
    /// A node's `Ready` condition is `False`.
    NodeNotReady,
    /// A node's `Ready` condition is `Unknown`: the control plane lost contact with the kubelet.
    NodeUnreachable,
    /// A node reports a pressure condition as `True`.
    NodePressure {
        /// Which one.
        pressure: NodePressure,
    },
    /// A deployment's rollout missed its progress deadline.
    RolloutStuck,
    /// A deployment's `ReplicaSet` could not create pods.
    ReplicaFailure {
        /// The condition's reason, for example `FailedCreate`.
        reason: String,
    },
    /// A deployment's `Available` condition is `False`.
    Unavailable,
}

impl ProblemKind {
    /// How bad this kind of problem is.
    pub fn severity(&self) -> Severity {
        match self {
            Self::CrashLoop
            | Self::ImagePull
            | Self::NodeNotReady
            | Self::NodeUnreachable
            | Self::ReplicaFailure { .. }
            | Self::Unavailable => Severity::Failing,
            Self::Pending { .. } | Self::NodePressure { .. } | Self::RolloutStuck => {
                Severity::Stuck
            }
        }
    }
}

/// One thing that is failing or stuck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// How bad it is; always `kind.severity()`.
    pub severity: Severity,
    /// What is wrong.
    pub kind: ProblemKind,
    /// The object it is about.
    pub object: ObjectRef,
    /// One sentence for the "Why" column, built from the cluster's own words and counts.
    pub summary: String,
    /// When the evidence began: a condition's transition time, or the first scheduler event
    /// still held, or the pod's creation for an unscheduled pod. `None` when the cluster gives no
    /// time. It is not "since the object was created" unless the summary says so.
    pub since: Option<SystemTime>,
    /// The least fresh input this problem was worked out from (rule A2): a problem from stale
    /// data is stale.
    pub freshness: Freshness,
}

/// A list of rows with how current it is.
#[derive(Debug)]
pub struct Evidence<'a, T> {
    /// The rows.
    pub rows: &'a [T],
    /// How current they are.
    pub freshness: Freshness,
}

/// What [`find_problems`] looks at. An input that is `None` was not available; the caller
/// reports that (rule A1), and its problems are simply not in the output.
///
/// A Pending problem appears at once when a `FailedScheduling` event exists for the pod: the
/// grace period ([`PENDING_GRACE`]) applies only to a pod that is Pending without such an event.
#[derive(Debug)]
pub struct ProblemInputs<'a> {
    /// The context the rows came from; goes into every [`ObjectRef`].
    pub context: &'a ContextId,
    /// Pods, from a watch over every namespace the caller can list.
    pub pods: Option<Evidence<'a, PodRow>>,
    /// Deployments.
    pub deployments: Option<Evidence<'a, DeploymentRow>>,
    /// Nodes.
    pub nodes: Option<Evidence<'a, NodeRow>>,
    /// Events. Only used to name why a pod is unscheduled.
    pub events: Option<Evidence<'a, EventRow>>,
    /// The current time, from the injected clock (rule C6).
    pub now: SystemTime,
    /// How long an unscheduled pod waits before it counts ([`PENDING_GRACE`]).
    pub pending_grace: Duration,
}

/// Every problem the inputs show, worst first, then by object (rule A7).
pub fn find_problems(inputs: &ProblemInputs<'_>) -> Vec<Problem> {
    let mut out = Vec::new();
    if let Some(pods) = &inputs.pods {
        for row in pods.rows {
            out.extend(pod_problem(inputs, pods.freshness, row));
        }
    }
    if let Some(deployments) = &inputs.deployments {
        for row in deployments.rows {
            deployment_problems(inputs, deployments.freshness, row, &mut out);
        }
    }
    if let Some(nodes) = &inputs.nodes {
        for row in nodes.rows {
            node_problems(inputs, nodes.freshness, row, &mut out);
        }
    }
    out.sort_by(|a, b| (a.severity, &a.object, &a.kind).cmp(&(b.severity, &b.object, &b.kind)));
    out
}

fn object(
    inputs: &ProblemInputs<'_>,
    kind: ResourceKind,
    ns: Option<&str>,
    name: &str,
) -> ObjectRef {
    ObjectRef {
        context: inputs.context.clone(),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

fn problem(
    kind: ProblemKind,
    object: ObjectRef,
    summary: String,
    since: Option<SystemTime>,
    freshness: Freshness,
) -> Problem {
    Problem {
        severity: kind.severity(),
        kind,
        object,
        summary,
        since,
        freshness,
    }
}

/// The pod's status without a leading `Init:`, which kubectl adds for init containers.
fn status_word(status: &str) -> &str {
    status.strip_prefix("Init:").unwrap_or(status)
}

fn pod_problem(inputs: &ProblemInputs<'_>, pods: Freshness, row: &PodRow) -> Option<Problem> {
    let obj = object(inputs, ResourceKind::Pod, Some(&row.namespace), &row.name);
    let status = status_word(&row.status);
    if status == "CrashLoopBackOff" {
        let summary = format!(
            "Container keeps crashing (status {}, {} restarts)",
            row.status, row.restarts
        );
        return Some(problem(ProblemKind::CrashLoop, obj, summary, None, pods));
    }
    if status == "ImagePullBackOff" || status == "ErrImagePull" {
        let summary = format!("Image cannot be pulled (status {})", row.status);
        return Some(problem(ProblemKind::ImagePull, obj, summary, None, pods));
    }
    if row.phase != PodPhase::Pending || row.node.is_some() {
        return None;
    }
    // Unscheduled. The scheduler's own message, when an event still holds it.
    let scheduling: Vec<&EventRow> = inputs
        .events
        .as_ref()
        .map_or(&[][..], |e| e.rows)
        .iter()
        .filter(|e| {
            e.event_type == EventType::Warning
                && e.reason == "FailedScheduling"
                && e.involved.0 == "Pod"
                && e.involved.1 == row.name
                && e.namespace == row.namespace
        })
        .collect();
    let aged = row.created.is_some_and(|created| {
        inputs
            .now
            .duration_since(created)
            .is_ok_and(|age| age >= inputs.pending_grace)
    });
    if scheduling.is_empty() && !aged {
        return None;
    }
    let latest = scheduling
        .iter()
        .max_by(|a, b| (a.last_seen, &a.message).cmp(&(b.last_seen, &b.message)));
    let reason = latest.map(|e| e.message.clone());
    let since = scheduling
        .iter()
        .filter_map(|e| e.first_seen)
        .chain(row.created)
        .min();
    let summary = match &reason {
        Some(message) => format!("Not scheduled: {message}"),
        None => "Not scheduled; the scheduler's reason is no longer available".to_owned(),
    };
    let freshness = match (&inputs.events, scheduling.is_empty()) {
        (Some(events), false) => pods.least_fresh(events.freshness),
        _ => pods,
    };
    Some(problem(
        ProblemKind::Pending { reason },
        obj,
        summary,
        since,
        freshness,
    ))
}

fn condition_since(conditions: &[crate::DeploymentCondition], kind: &str) -> Option<SystemTime> {
    conditions
        .iter()
        .find(|c| c.kind == kind)
        .and_then(|c| c.last_transition)
}

fn deployment_problems(
    inputs: &ProblemInputs<'_>,
    freshness: Freshness,
    row: &DeploymentRow,
    out: &mut Vec<Problem>,
) {
    let obj = || {
        object(
            inputs,
            ResourceKind::Deployment,
            Some(&row.namespace),
            &row.name,
        )
    };
    let counts = format!("{} of {} replicas available", row.available, row.desired);
    let said = |kind: &str| -> String {
        row.conditions
            .iter()
            .find(|c| c.kind == kind && !c.message.is_empty())
            .map_or_else(String::new, |c| format!(": {}", c.message))
    };
    match &row.rollout {
        crate::RolloutState::Stalled => out.push(problem(
            ProblemKind::RolloutStuck,
            obj(),
            format!(
                "Rollout exceeded its progress deadline{}",
                said("Progressing")
            ),
            condition_since(&row.conditions, "Progressing"),
            freshness,
        )),
        crate::RolloutState::ReplicaFailure { reason } => out.push(problem(
            ProblemKind::ReplicaFailure {
                reason: reason.clone(),
            },
            obj(),
            format!(
                "Pods cannot be created ({reason}){}",
                said("ReplicaFailure")
            ),
            condition_since(&row.conditions, "ReplicaFailure"),
            freshness,
        )),
        crate::RolloutState::Complete
        | crate::RolloutState::InProgress
        | crate::RolloutState::Other(_)
        | crate::RolloutState::Unknown => {}
    }
    let unavailable = row
        .conditions
        .iter()
        .any(|c| c.kind == "Available" && c.status == ConditionStatus::False);
    if unavailable {
        out.push(problem(
            ProblemKind::Unavailable,
            obj(),
            counts,
            condition_since(&row.conditions, "Available"),
            freshness,
        ));
    }
}

fn node_problems(
    inputs: &ProblemInputs<'_>,
    freshness: Freshness,
    row: &NodeRow,
    out: &mut Vec<Problem>,
) {
    let obj = || object(inputs, ResourceKind::Node, None, &row.name);
    let find = |kind: &str| row.conditions.iter().find(|c| c.kind == kind);
    let detail = |kind: &str| -> String {
        match find(kind) {
            Some(c) if !c.reason.is_empty() && !c.message.is_empty() => {
                format!(": {}: {}", c.reason, c.message)
            }
            Some(c) if !c.message.is_empty() => format!(": {}", c.message),
            Some(c) if !c.reason.is_empty() => format!(": {}", c.reason),
            Some(_) | None => String::new(),
        }
    };
    let since = |kind: &str| find(kind).and_then(|c| c.last_transition);
    match row.ready {
        NodeReady::Ready => {}
        NodeReady::NotReady => out.push(problem(
            ProblemKind::NodeNotReady,
            obj(),
            format!("NotReady{}", detail("Ready")),
            since("Ready"),
            freshness,
        )),
        NodeReady::Unknown => out.push(problem(
            ProblemKind::NodeUnreachable,
            obj(),
            format!(
                "Status unknown; the control plane lost contact with the kubelet{}",
                detail("Ready")
            ),
            since("Ready"),
            freshness,
        )),
    }
    for pressure in &row.pressures {
        let kind = pressure.condition_kind();
        out.push(problem(
            ProblemKind::NodePressure {
                pressure: *pressure,
            },
            obj(),
            format!("{kind} is True{}", detail(kind)),
            since(kind),
            freshness,
        ));
    }
}

#[cfg(test)]
mod tests;
