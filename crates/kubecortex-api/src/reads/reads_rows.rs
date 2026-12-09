//! Typed state into the lines a model may read (rule D7). Every function takes the rows the
//! screens use and writes one short line per object from an **allow-list of fields**: a field not
//! named here cannot reach a request, whatever it holds. Free text written by someone else (an
//! event message, a container's waiting message, an image reference) goes through the log masker
//! and is cut to a fixed length. Labels, annotations, container commands and arguments,
//! environment values, release notes and diff bodies are never read here.

use super::mask::mask_text;
use super::view::KeyNames;
use kubecortex_core::{
    Cell, ChangeKind, ConditionStatus, ContainerState, DeploymentCondition, DeploymentRow,
    DeploymentStrategy, DetailSection, EventRow, EventType, KindDetail, KindRow, NodeReady,
    NodeRow, PodCondition, PodDetail, PodPhase, PodRow, Problem, ReleaseDiff, ReleaseRow,
    RolloutState, SecretRow, SectionBody, Severity, TaintEffect, TopologyOutcome, age_since,
    human_age,
};
use std::time::SystemTime;

/// The longest free-text field kept in a line.
const FREE_TEXT_CAP: usize = 300;
/// The most events one read lists (the newest).
pub(crate) const MAX_EVENTS: usize = 60;

/// Free text from the cluster: masked, on one line, cut.
pub(crate) fn free_text(text: &str) -> String {
    let one_line = mask_text(text);
    let mut out: String = one_line.chars().take(FREE_TEXT_CAP).collect();
    if one_line.chars().count() > FREE_TEXT_CAP {
        out.push_str(" (cut)");
    }
    out
}

fn tail_of(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(": {}", free_text(text))
    }
}

fn phase_word(phase: &PodPhase) -> &str {
    match phase {
        PodPhase::Pending => "Pending",
        PodPhase::Running => "Running",
        PodPhase::Succeeded => "Succeeded",
        PodPhase::Failed => "Failed",
        PodPhase::Unknown => "Unknown",
        PodPhase::Other(text) => text,
    }
}

/// One line per pod, optionally only the pod called `name`.
pub(crate) fn pod_lines(rows: &[PodRow], name: Option<&str>) -> Vec<String> {
    let mut rows: Vec<&PodRow> = rows
        .iter()
        .filter(|p| name.is_none_or(|n| p.name == n))
        .collect();
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    rows.iter()
        .map(|p| {
            format!(
                "{}/{} {} (phase {}) ready {}/{} restarts {} node {}",
                p.namespace,
                p.name,
                free_text(&p.status),
                phase_word(&p.phase),
                p.ready.ready,
                p.ready.total,
                p.restarts,
                p.node.as_deref().unwrap_or("none"),
            )
        })
        .collect()
}

fn container_state(state: &ContainerState) -> String {
    match state {
        ContainerState::Running { .. } => "running".to_owned(),
        ContainerState::Waiting { reason, message } => {
            format!("waiting ({}){}", free_text(reason), tail_of(message))
        }
        ContainerState::Terminated {
            reason, exit_code, ..
        } => format!("terminated ({}), exit code {exit_code}", free_text(reason)),
        ContainerState::Unknown => "state not reported".to_owned(),
    }
}

fn status_word(status: &ConditionStatus) -> &str {
    match status {
        ConditionStatus::True => "True",
        ConditionStatus::False => "False",
        ConditionStatus::Unknown => "Unknown",
        ConditionStatus::Other(text) => text,
    }
}

fn pod_condition(c: &PodCondition) -> String {
    let reason = if c.reason.is_empty() {
        String::new()
    } else {
        format!(" ({})", free_text(&c.reason))
    };
    format!(
        "condition {} {}{}{}",
        c.kind,
        status_word(&c.status),
        reason,
        tail_of(&c.message)
    )
}

/// The lines of one pod: status, owner, containers and conditions. No labels, annotations,
/// commands, arguments or environment.
pub(crate) fn pod_detail_lines(detail: &PodDetail) -> Vec<String> {
    let mut lines = pod_lines(std::slice::from_ref(&detail.row), None);
    if let Some(owner) = &detail.owner {
        lines.push(format!("owner {} {}", owner.kind, owner.name));
    }
    for c in &detail.containers {
        let last = c.last_termination.as_ref().map_or_else(String::new, |s| {
            format!("; last ended: {}", container_state(s))
        });
        lines.push(format!(
            "container {} image {} ready {} restarts {}: {}{last}",
            c.name,
            free_text(&c.image),
            c.ready,
            c.restarts,
            container_state(&c.state),
        ));
    }
    lines.extend(detail.conditions.iter().map(pod_condition));
    lines
}

fn rollout_word(state: &RolloutState) -> String {
    match state {
        RolloutState::Complete => "rollout complete".to_owned(),
        RolloutState::InProgress => "rollout in progress".to_owned(),
        RolloutState::Stalled => "rollout stalled (progress deadline exceeded)".to_owned(),
        RolloutState::ReplicaFailure { reason } => {
            format!("replicas cannot be created ({})", free_text(reason))
        }
        RolloutState::Other(text) => format!("rollout: {}", free_text(text)),
        RolloutState::Unknown => "rollout state not reported".to_owned(),
    }
}

fn strategy_word(strategy: &DeploymentStrategy) -> String {
    match strategy {
        DeploymentStrategy::RollingUpdate {
            max_surge,
            max_unavailable,
        } => format!("RollingUpdate (surge {max_surge}, unavailable {max_unavailable})"),
        DeploymentStrategy::Recreate => "Recreate".to_owned(),
        DeploymentStrategy::Other(text) => free_text(text),
    }
}

fn deployment_condition(c: &DeploymentCondition) -> String {
    format!(
        "condition {} {} ({}){}",
        c.kind,
        status_word(&c.status),
        free_text(&c.reason),
        tail_of(&c.message)
    )
}

/// The lines of the deployment called `name` in the rows (or of every one when `name` is `None`).
/// Environment is not read: a Deployment row has none.
pub(crate) fn deployment_lines(rows: &[DeploymentRow], name: Option<&str>) -> Vec<String> {
    let mut rows: Vec<&DeploymentRow> = rows
        .iter()
        .filter(|d| name.is_none_or(|n| d.name == n))
        .collect();
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    let mut lines = Vec::new();
    for d in rows {
        lines.push(format!(
            "{}/{} desired {} ready {} updated {} available {}, {}{}, strategy {}",
            d.namespace,
            d.name,
            d.desired,
            d.ready,
            d.updated,
            d.available,
            rollout_word(&d.rollout),
            if d.paused { ", paused" } else { "" },
            strategy_word(&d.strategy),
        ));
        for image in &d.images {
            lines.push(format!("image {}", free_text(image)));
        }
        lines.extend(d.conditions.iter().map(deployment_condition));
    }
    lines
}

fn node_ready_word(ready: NodeReady) -> &'static str {
    match ready {
        NodeReady::Ready => "Ready",
        NodeReady::NotReady => "NotReady",
        NodeReady::Unknown => "Unknown",
    }
}

fn taint_effect(effect: &TaintEffect) -> &str {
    match effect {
        TaintEffect::NoSchedule => "NoSchedule",
        TaintEffect::PreferNoSchedule => "PreferNoSchedule",
        TaintEffect::NoExecute => "NoExecute",
        TaintEffect::Other(text) => text,
    }
}

/// One line per node. A taint's value is not read, only its key and effect.
pub(crate) fn node_lines(rows: &[NodeRow]) -> Vec<String> {
    let mut rows: Vec<&NodeRow> = rows.iter().collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows.iter()
        .map(|n| {
            let taints: Vec<String> = n
                .taints
                .iter()
                .map(|t| format!("{}:{}", free_text(&t.key), taint_effect(&t.effect)))
                .collect();
            format!(
                "{} {}{} roles {} kubelet {} zone {} taints [{}]",
                n.name,
                node_ready_word(n.ready),
                if n.unschedulable { ", cordoned" } else { "" },
                if n.roles.is_empty() {
                    "none".to_owned()
                } else {
                    n.roles.join(",")
                },
                n.kubelet_version.as_deref().unwrap_or("not reported"),
                n.zone.as_deref().unwrap_or("none"),
                taints.join(", "),
            )
        })
        .collect()
}

fn event_type_word(kind: &EventType) -> &str {
    match kind {
        EventType::Normal => "Normal",
        EventType::Warning => "Warning",
        EventType::Other(text) => text,
    }
}

/// The newest [`MAX_EVENTS`] events, about the object `name` when given, newest last.
pub(crate) fn event_lines(rows: &[EventRow], name: Option<&str>, now: SystemTime) -> Vec<String> {
    let mut rows: Vec<&EventRow> = rows
        .iter()
        .filter(|e| name.is_none_or(|n| e.involved.1 == n))
        .collect();
    rows.sort_by(|a, b| {
        (a.last_seen, &a.namespace, &a.involved, &a.reason).cmp(&(
            b.last_seen,
            &b.namespace,
            &b.involved,
            &b.reason,
        ))
    });
    let skip = rows.len().saturating_sub(MAX_EVENTS);
    rows.iter()
        .skip(skip)
        .map(|e| {
            let seen = e.last_seen.map_or_else(
                || "time not reported".to_owned(),
                |t| format!("{} ago", age_since(t, now)),
            );
            format!(
                "{} {} {}/{} in {} x{} ({seen}){}",
                event_type_word(&e.event_type),
                free_text(&e.reason),
                e.involved.0,
                e.involved.1,
                e.namespace,
                e.count,
                tail_of(&e.message),
            )
        })
        .collect()
}

/// One line per release.
pub(crate) fn release_lines(rows: &[ReleaseRow], name: Option<&str>) -> Vec<String> {
    let mut rows: Vec<&ReleaseRow> = rows
        .iter()
        .filter(|r| name.is_none_or(|n| r.name == n))
        .collect();
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    rows.iter()
        .map(|r| {
            format!(
                "{}/{} revision {} {} chart {} app {}",
                r.namespace,
                r.name,
                r.revision,
                r.status.label(),
                r.chart_version.as_deref().unwrap_or("not reported"),
                r.app_version.as_deref().unwrap_or("not reported"),
            )
        })
        .collect()
}

fn change_word(change: ChangeKind) -> &'static str {
    match change {
        ChangeKind::Added => "added",
        ChangeKind::Removed => "removed",
        ChangeKind::Changed => "changed",
        ChangeKind::Unchanged => "unchanged",
    }
}

/// The objects that differ between two revisions: kind, name and how, with counts. Never a body,
/// a value or a redacted line (D7).
pub(crate) fn diff_lines(diff: &ReleaseDiff) -> Vec<String> {
    let differing: Vec<_> = diff
        .objects
        .iter()
        .filter(|o| o.change != ChangeKind::Unchanged)
        .collect();
    let mut lines = vec![format!(
        "revision {} compared with revision {}: {} of {} objects differ",
        diff.to,
        diff.from,
        differing.len(),
        diff.objects.len()
    )];
    for o in differing {
        let place = o
            .namespace
            .as_ref()
            .map_or_else(|| o.name.clone(), |ns| format!("{ns}/{}", o.name));
        lines.push(format!("{} {} {place}", o.kind, change_word(o.change)));
    }
    lines
}

fn severity_word(severity: Severity) -> &'static str {
    match severity {
        Severity::Failing => "failing",
        Severity::Stuck => "stuck",
    }
}

/// One line per problem, worst first (the order the engine gives).
pub(crate) fn problem_lines(problems: &[Problem]) -> Vec<String> {
    problems
        .iter()
        .map(|p| {
            let place = p.object.namespace.as_ref().map_or_else(
                || p.object.name.clone(),
                |ns| format!("{ns}/{}", p.object.name),
            );
            format!(
                "{} {} {place}: {}",
                severity_word(p.severity),
                p.object.kind,
                free_text(&p.summary)
            )
        })
        .collect()
}

/// A cell as text. Closed over `Cell`: a new variant must be placed here.
pub(crate) fn cell_text(cell: &Cell, now: SystemTime) -> String {
    match cell {
        Cell::Text(text) => free_text(text),
        Cell::Count { have, want, .. } => format!("{have}/{want}"),
        Cell::Status { label, .. } => free_text(label),
        Cell::Number(n) => n.to_string(),
        Cell::Time(at) => format!("{} ago", age_since(*at, now)),
        Cell::Duration(d) => human_age(*d),
        Cell::None => "none".to_owned(),
        Cell::Unknown { reason } => format!("not known ({})", free_text(reason)),
    }
}

/// One line per row of a generic list, cells in column order.
pub(crate) fn kind_row_lines(rows: &[KindRow], names: &[&str], now: SystemTime) -> Vec<String> {
    rows.iter()
        .map(|row| {
            let cells: Vec<String> = row
                .cells
                .iter()
                .enumerate()
                .map(|(n, c)| match names.get(n) {
                    Some(column) => format!("{column} {}", cell_text(c, now)),
                    None => cell_text(c, now),
                })
                .collect();
            cells.join("; ")
        })
        .collect()
}

fn section_lines(section: &DetailSection, now: SystemTime, out: &mut Vec<String>) {
    match &section.body {
        SectionBody::Note(text) => out.push(format!("{}: {}", section.title, free_text(text))),
        SectionBody::Rows { columns, rows } => {
            for row in rows {
                let cells: Vec<String> = row
                    .iter()
                    .zip(columns.iter().chain(std::iter::repeat(&String::new())))
                    .map(|(c, col)| format!("{col} {}", cell_text(c, now)).trim().to_owned())
                    .collect();
                out.push(format!("{}: {}", section.title, cells.join("; ")));
            }
        }
        SectionBody::Pills(pills) => {
            let words: Vec<String> = pills.iter().map(|(_, w)| free_text(w)).collect();
            out.push(format!("{}: {}", section.title, words.join(", ")));
        }
        SectionBody::Links(links) => {
            let names: Vec<String> = links.iter().map(|l| free_text(&l.label)).collect();
            out.push(format!("{}: {}", section.title, names.join(", ")));
        }
    }
}

/// The sections of a detail, as lines. Used for network policies, whose sections say in words
/// what the policy selects and lets through.
pub(crate) fn detail_lines(detail: &KindDetail, now: SystemTime) -> Vec<String> {
    let mut lines = Vec::new();
    for (label, cell) in &detail.facts {
        lines.push(format!("{label}: {}", cell_text(cell, now)));
    }
    for section in &detail.sections {
        section_lines(section, now, &mut lines);
    }
    lines
}

/// The key names and sizes of a `ConfigMap` from its detail's `Keys` section. `None` when the
/// detail has no such section (then nothing is claimed about the keys).
pub(crate) fn config_keys(object: &str, detail: &KindDetail) -> Option<KeyNames> {
    let section = detail.sections.iter().find(|s| s.title == "Keys")?;
    let mut keys = Vec::new();
    match &section.body {
        SectionBody::Rows { rows, .. } => {
            for row in rows {
                let name = match row.first() {
                    Some(Cell::Text(name)) => name.clone(),
                    _ => return None,
                };
                let size = match row.get(1) {
                    Some(Cell::Number(n)) => usize::try_from(*n).unwrap_or(usize::MAX),
                    _ => return None,
                };
                keys.push((name, size));
            }
        }
        SectionBody::Note(_) => {}
        SectionBody::Links(_) | SectionBody::Pills(_) => return None,
    }
    Some(KeyNames {
        object: object.to_owned(),
        keys,
    })
}

/// The key names and sizes of a Secret row. Values are not in the row.
pub(crate) fn secret_keys(row: &SecretRow) -> KeyNames {
    KeyNames {
        object: format!("{}/{}", row.namespace, row.name),
        keys: row
            .keys
            .iter()
            .map(|k| {
                (
                    k.name.clone(),
                    usize::try_from(k.bytes).unwrap_or(usize::MAX),
                )
            })
            .collect(),
    }
}

/// The topology as lines: each object with its readiness, then each link with the engine's reason.
pub(crate) fn topology_lines(outcome: &TopologyOutcome) -> Result<Vec<String>, String> {
    match outcome {
        TopologyOutcome::View(view) => {
            let graph = &view.graph;
            let name_of = |id: &kubecortex_core::NodeId| {
                graph.nodes.iter().find(|n| &n.id == id).map_or_else(
                    || id.0.clone(),
                    |n| format!("{} {}", n.kind.label(), n.name),
                )
            };
            let mut lines: Vec<String> = graph
                .nodes
                .iter()
                .map(|n| {
                    format!(
                        "{} {}{} ({})",
                        n.kind.label(),
                        n.namespace
                            .as_ref()
                            .map_or_else(String::new, |ns| format!("{ns}/")),
                        n.name,
                        n.readiness.label()
                    )
                })
                .collect();
            lines.extend(graph.edges.iter().map(|e| {
                format!(
                    "{} -> {}: {}",
                    name_of(&e.from),
                    name_of(&e.to),
                    free_text(&e.why)
                )
            }));
            lines.extend(
                graph
                    .missing
                    .iter()
                    .map(|m| format!("not read: {} ({})", m.kind, m.why)),
            );
            Ok(lines)
        }
        TopologyOutcome::NoWorkloads => Ok(vec!["no workloads in this namespace".to_owned()]),
        TopologyOutcome::Connecting { waiting } => Err(format!(
            "the topology had not finished loading: waiting for {}",
            waiting.join(", ")
        )),
        TopologyOutcome::NoAccess { kinds } => Err(format!(
            "no access to any workload kind ({})",
            kinds
                .iter()
                .map(|k| format!("{}: {}", k.kind, k.why))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        TopologyOutcome::Unsupported { reason } => Err(format!("not supported: {reason}")),
    }
}
