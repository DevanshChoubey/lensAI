//! The words and colours of a node row: the status pill, the pods figure, the taints, the
//! conditions. Readiness, pressures and pod counts are worked out in `lensai-core` and `lensai-api`
//! (rule C5); this only names them and picks a colour, exhaustively (rule A3).

use crate::screens::{Feeds, PillTone};
use crate::theme::Palette;
use egui::Color32;
use lensai_api::Api;
use lensai_core::{
    Cell, ConditionStatus, NodeCondition, NodePressure, NodeReady, NodeRow, NodeTaint,
    NodeUsageCells, QueryResult, ResultScope, TaintEffect, Tone,
};
use std::collections::BTreeMap;

/// How many pods each node runs, as `Api::pods_per_node` answered, or why there is no answer.
/// A missing figure is never a zero (rule A1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PodCounts {
    /// The engine's count, from a list that covers every namespace.
    Counted(BTreeMap<String, u32>),
    /// No count, with the reason in words: shown on hover, never replaced by a number.
    Unavailable(String),
}

impl PodCounts {
    /// Asks the engine for the counts over the pods watch and the scope it was opened with.
    pub(super) fn from_feeds(feeds: &Feeds<'_>, scope: &lensai_core::NamespaceScope) -> Self {
        let Some(watch) = feeds.pods.watch else {
            return Self::Unavailable("the pods list is not open".to_owned());
        };
        match feeds.api.pods_per_node(watch, scope) {
            None => Self::Unavailable("the pods list has not answered yet".to_owned()),
            Some(QueryResult::Value(snapshot)) => match snapshot.scope {
                ResultScope::Complete => Self::Counted(snapshot.value),
                ResultScope::Partial { missing } => Self::Unavailable(format!(
                    "the pods list is partial ({}), so a count per node would be too low",
                    missing.join("; ")
                )),
            },
            Some(QueryResult::Unsupported { reason }) => Self::Unavailable(reason),
            Some(QueryResult::Error(error)) => {
                Self::Unavailable(format!("the pods list failed: {}", error.message))
            }
        }
    }

    /// The count for `node`, when there is one. A node the complete count does not mention runs
    /// no non-terminated pods.
    pub(super) fn of(&self, node: &str) -> Option<u32> {
        match self {
            Self::Counted(counts) => Some(counts.get(node).copied().unwrap_or(0)),
            Self::Unavailable(_) => None,
        }
    }
}

/// The CPU and Memory figures of each node, as `Api::node_usage` made them from the metrics poll.
/// Before the first answer there are none, which is not "unknown": the poll has not finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Usage {
    /// The metrics have not been read yet.
    Reading,
    /// The engine's cells, one pair per node (`Cell::Unknown` naming why where there is none).
    Cells(BTreeMap<String, NodeUsageCells>),
}

impl Usage {
    /// Asks the engine for the cells of `rows` over the latest metrics answer.
    pub(super) fn from_feeds(feeds: &Feeds<'_>, rows: &[NodeRow]) -> Self {
        feeds.metrics.map_or(Self::Reading, |metrics| {
            Self::Cells(Api::node_usage(rows, metrics))
        })
    }

    /// The CPU cell of `node`; `None` while reading, or when the engine made none for it.
    pub(super) fn cpu(&self, node: &str) -> Option<&Cell> {
        match self {
            Self::Reading => None,
            Self::Cells(cells) => cells.get(node).map(|c| &c.cpu),
        }
    }

    /// The CPU percent of `node`, the sort key of the CPU column; `None` while reading and when
    /// the engine has no percent for it.
    pub(super) fn cpu_percent(&self, node: &str) -> Option<u32> {
        match self {
            Self::Reading => None,
            Self::Cells(cells) => cells.get(node).and_then(|c| c.cpu_percent),
        }
    }

    /// The Memory percent of `node`; see [`Usage::cpu_percent`].
    pub(super) fn memory_percent(&self, node: &str) -> Option<u32> {
        match self {
            Self::Reading => None,
            Self::Cells(cells) => cells.get(node).and_then(|c| c.memory_percent),
        }
    }

    /// The Memory cell of `node`; see [`Usage::cpu`].
    pub(super) fn memory(&self, node: &str) -> Option<&Cell> {
        match self {
            Self::Reading => None,
            Self::Cells(cells) => cells.get(node).map(|c| &c.memory),
        }
    }
}

/// What a CPU or Memory cell says, its colour and, when there is no figure, why. The tone is the
/// engine's (rule C5); nothing is compared here. A cell that is not a status (the engine makes
/// only `Status` and `Unknown`) is shown as the unknown it cannot be drawn as.
pub(super) fn usage_text(
    p: &Palette,
    cell: Option<&Cell>,
    usage: &Usage,
) -> (String, Color32, Option<String>) {
    match cell {
        Some(Cell::Status { tone, label }) => {
            let color = match tone {
                Tone::Ok => p.ink,
                Tone::Warn => p.warn,
                Tone::Bad => p.bad,
                Tone::Idle => p.ink_3,
            };
            (label.clone(), color, None)
        }
        Some(Cell::Unknown { reason }) => (
            "unknown".to_owned(),
            p.ink_3,
            Some(format!("No figure: {reason}.")),
        ),
        Some(
            Cell::Text(_)
            | Cell::Count { .. }
            | Cell::Number(_)
            | Cell::Time(_)
            | Cell::Duration(_)
            | Cell::None,
        ) => (
            "unknown".to_owned(),
            p.ink_3,
            Some("No figure: the engine gave a cell this column cannot show.".to_owned()),
        ),
        None => match usage {
            Usage::Reading => (
                "reading".to_owned(),
                p.ink_3,
                Some("The metrics have not been read yet.".to_owned()),
            ),
            Usage::Cells(_) => (
                "unknown".to_owned(),
                p.ink_3,
                Some("No figure: the engine made none for this node.".to_owned()),
            ),
        },
    }
}

/// The pods cell: "38 / 58". `allocatable_pods == None` means the kubelet has not reported it, so
/// it reads "not reported". Returns the text and, when a figure is missing, why.
pub(super) fn pods_text(counts: &PodCounts, row: &NodeRow) -> (String, Option<String>) {
    let allocatable = row
        .allocatable_pods
        .map_or_else(|| "not reported".to_owned(), |n| n.to_string());
    match counts {
        PodCounts::Counted(_) => {
            let count = counts.of(&row.name).unwrap_or(0);
            let hover = row
                .allocatable_pods
                .is_none()
                .then(|| "The kubelet has not reported how many pods the node can run.".to_owned());
            (format!("{count} / {allocatable}"), hover)
        }
        PodCounts::Unavailable(reason) => ("n/a".to_owned(), Some(format!("No count: {reason}."))),
    }
}

/// The kubelet version, or "not reported" when the row has none.
pub(super) fn version_text(row: &NodeRow) -> String {
    row.kubelet_version
        .clone()
        .unwrap_or_else(|| "not reported".to_owned())
}

/// The roles, comma separated; kubectl prints `<none>` for no role.
pub(super) fn roles_text(row: &NodeRow) -> String {
    if row.roles.is_empty() {
        "none".to_owned()
    } else {
        row.roles.join(", ")
    }
}

/// The readiness word.
fn ready_word(ready: NodeReady) -> &'static str {
    match ready {
        NodeReady::Ready => "Ready",
        NodeReady::NotReady => "NotReady",
        NodeReady::Unknown => "Unknown",
    }
}

/// The pressure in words, for the status pill.
fn pressure_word(pressure: NodePressure) -> &'static str {
    match pressure {
        NodePressure::Memory => "memory pressure",
        NodePressure::Disk => "disk pressure",
        NodePressure::Pid => "PID pressure",
        NodePressure::NetworkUnavailable => "network unavailable",
    }
}

/// The words on the status pill: the readiness, ", cordoned" for a node that takes no new pods
/// (`spec.unschedulable`, which kubectl prints as `SchedulingDisabled`), and each pressure the
/// row reports, so an amber pill always says why.
pub(super) fn status_label(row: &NodeRow) -> String {
    let mut label = ready_word(row.ready).to_owned();
    if row.unschedulable {
        label.push_str(", cordoned");
    }
    for pressure in &row.pressures {
        label.push_str(", ");
        label.push_str(pressure_word(*pressure));
    }
    label
}

/// How the status pill is coloured: a node that is not ready (or whose readiness is not known)
/// is bad; a cordoned node or one under pressure is a warning; the rest is ok.
pub(super) fn status_tone(row: &NodeRow) -> PillTone {
    match row.ready {
        NodeReady::NotReady | NodeReady::Unknown => PillTone::Bad,
        NodeReady::Ready if row.unschedulable || !row.pressures.is_empty() => PillTone::Warn,
        NodeReady::Ready => PillTone::Ok,
    }
}

/// What the status pill's hover explains, or `None` for a plain ready node.
pub(super) fn status_detail(row: &NodeRow) -> Option<String> {
    let mut lines = Vec::new();
    match row.ready {
        NodeReady::Ready => {}
        NodeReady::NotReady => lines.push("The kubelet reports the node unhealthy.".to_owned()),
        NodeReady::Unknown => lines.push(
            "The node controller lost contact with the kubelet, or the node reports no Ready \
             condition."
                .to_owned(),
        ),
    }
    if row.unschedulable {
        lines.push("Cordoned (SchedulingDisabled): no new pods are scheduled on it.".to_owned());
    }
    if !row.pressures.is_empty() {
        let names: Vec<&str> = row.pressures.iter().map(|p| p.condition_kind()).collect();
        lines.push(format!("Under pressure: {}.", names.join(", ")));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The status of a condition, as written.
pub(super) fn condition_status_word(status: &ConditionStatus) -> String {
    match status {
        ConditionStatus::True => "True".to_owned(),
        ConditionStatus::False => "False".to_owned(),
        ConditionStatus::Unknown => "Unknown".to_owned(),
        ConditionStatus::Other(other) => other.clone(),
    }
}

/// How a condition's status is coloured. `Ready` is good when `True`; the four pressure
/// conditions are good when `False`; any other condition type is neutral, because the app does
/// not know which way is good.
pub(super) fn condition_tone(condition: &NodeCondition) -> PillTone {
    let is_pressure = NodePressure::ALL
        .iter()
        .any(|p| p.condition_kind() == condition.kind);
    let good_when_true = condition.kind == "Ready";
    if !is_pressure && !good_when_true {
        return PillTone::Idle;
    }
    match (&condition.status, good_when_true) {
        (ConditionStatus::True, true) | (ConditionStatus::False, false) => PillTone::Ok,
        (ConditionStatus::False, true)
        | (ConditionStatus::True, false)
        | (ConditionStatus::Unknown, _) => PillTone::Bad,
        (ConditionStatus::Other(_), _) => PillTone::Idle,
    }
}

/// A taint as kubectl writes it: `key=value:Effect`, or `key:Effect` when it has no value.
pub(super) fn taint_text(taint: &NodeTaint) -> String {
    let effect = match &taint.effect {
        TaintEffect::NoSchedule => "NoSchedule",
        TaintEffect::PreferNoSchedule => "PreferNoSchedule",
        TaintEffect::NoExecute => "NoExecute",
        TaintEffect::Other(other) => other.as_str(),
    };
    if taint.value.is_empty() {
        format!("{}:{effect}", taint.key)
    } else {
        format!("{}={}:{effect}", taint.key, taint.value)
    }
}

/// How a taint is coloured: `NoExecute` evicts pods, so it is bad; the other effects keep pods
/// away and are warnings.
pub(super) fn taint_tone(taint: &NodeTaint) -> PillTone {
    match &taint.effect {
        TaintEffect::NoExecute => PillTone::Bad,
        TaintEffect::NoSchedule | TaintEffect::PreferNoSchedule | TaintEffect::Other(_) => {
            PillTone::Warn
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(pairs: &[(&str, u32)]) -> PodCounts {
        PodCounts::Counted(pairs.iter().map(|(n, c)| ((*n).to_owned(), *c)).collect())
    }

    #[test]
    fn a_node_the_complete_count_omits_runs_no_pods_and_an_unavailable_count_says_nothing() {
        // derived: pods_per_node only lists nodes with a non-terminated pod, so over a complete
        // list a missing node runs none; with no count there is no figure at all.
        assert_eq!(counts(&[("a", 3)]).of("a"), Some(3));
        assert_eq!(counts(&[("a", 3)]).of("b"), Some(0));
        assert_eq!(PodCounts::Unavailable("x".to_owned()).of("a"), None);
    }
}
