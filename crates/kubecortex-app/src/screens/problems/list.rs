//! The problems table: severity, kind, object, why, since and (only when something is not live)
//! how fresh the evidence is. Rows keep the engine's order, worst first (rule A7).

use crate::screens::events::Target;
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::{ClockZone, ContentCtx, format_hms};
use egui::{RichText, Ui};
use kubecortex_core::{
    Freshness, NodePressure, Problem, ProblemKind, Severity, age_since, sanitize_log_text,
};

const SEVERITY: usize = 0;
const KIND: usize = 1;
const OBJECT: usize = 2;
const WHY: usize = 3;
const SINCE: usize = 4;
const DATA: usize = 5;
const ASK: usize = 6;

const fn column(title: &'static str, width: Option<f32>, min_width: f32, optional: bool) -> Column {
    Column {
        title,
        width,
        min_width,
        right: false,
        enabled: true,
        optional,
    }
}

pub(super) const COLUMNS: [Column; 7] = [
    column("Severity", Some(104.0), 104.0, false),
    column("Kind", Some(150.0), 150.0, false),
    column("Object", Some(270.0), 270.0, false),
    column("Why", None, 260.0, false),
    column("Since", Some(96.0), 96.0, false),
    column("Evidence", Some(190.0), 190.0, false),
    // The row's "AI CLI" handoff (the mock's `handoffBtn("problem", o, true)`).
    column("", Some(96.0), 96.0, false),
];

/// The word on a severity pill: exhaustive over [`Severity`] (rule A3).
pub(in crate::screens) fn severity_word(severity: Severity) -> &'static str {
    match severity {
        Severity::Failing => "Failing",
        Severity::Stuck => "Stuck",
    }
}

/// The word on a problem's status pill (the mock's `.st` in "Needs attention"): the specific
/// status, not just the severity. Exhaustive over [`ProblemKind`] (rule A3). `ImagePull` covers
/// `ImagePullBackOff` and `ErrImagePull`, which the engine does not tell apart, so it says
/// "Image pull" rather than naming one of them.
pub(in crate::screens) fn status_word(kind: &ProblemKind) -> &'static str {
    match kind {
        ProblemKind::CrashLoop => "CrashLoopBackOff",
        ProblemKind::ImagePull => "Image pull",
        ProblemKind::Pending { .. } => "Pending",
        ProblemKind::NodeNotReady => "NotReady",
        ProblemKind::NodeUnreachable => "Unreachable",
        ProblemKind::NodePressure { .. } => "Pressure",
        ProblemKind::RolloutStuck => "Rollout stuck",
        ProblemKind::ReplicaFailure { .. } => "ReplicaFailure",
        ProblemKind::Unavailable => "Unavailable",
    }
}

/// What a problem row's button does (the mock's "Ask why", "Events" and "Node").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::screens) enum RowAction {
    /// Ask the assistant why (the user's press is what sends it; rule D6).
    AskWhy,
    /// Go to the Events screen.
    Events,
    /// Go to the Nodes screen.
    Node,
}

/// The button for a kind of problem. Exhaustive over [`ProblemKind`] (rule A3).
pub(in crate::screens) fn row_action(kind: &ProblemKind) -> RowAction {
    match kind {
        ProblemKind::CrashLoop => RowAction::AskWhy,
        ProblemKind::NodeNotReady
        | ProblemKind::NodeUnreachable
        | ProblemKind::NodePressure { .. } => RowAction::Node,
        ProblemKind::ImagePull
        | ProblemKind::Pending { .. }
        | ProblemKind::RolloutStuck
        | ProblemKind::ReplicaFailure { .. }
        | ProblemKind::Unavailable => RowAction::Events,
    }
}

pub(in crate::screens) fn severity_tone(severity: Severity) -> PillTone {
    match severity {
        Severity::Failing => PillTone::Bad,
        Severity::Stuck => PillTone::Warn,
    }
}

/// What kind of problem it is, in words. Exhaustive over [`ProblemKind`] (rule A3). A reason the
/// cluster gave is made safe to draw (rule D5).
pub(in crate::screens) fn kind_label(kind: &ProblemKind) -> String {
    match kind {
        ProblemKind::CrashLoop => "Crash loop".to_owned(),
        ProblemKind::ImagePull => "Image pull failing".to_owned(),
        ProblemKind::Pending { .. } => "Cannot be scheduled".to_owned(),
        ProblemKind::NodeNotReady => "Node not ready".to_owned(),
        ProblemKind::NodeUnreachable => "Node unreachable".to_owned(),
        ProblemKind::NodePressure { pressure } => match pressure {
            NodePressure::Memory => "Memory pressure",
            NodePressure::Disk => "Disk pressure",
            NodePressure::Pid => "Process pressure",
            NodePressure::NetworkUnavailable => "Network unavailable",
        }
        .to_owned(),
        ProblemKind::RolloutStuck => "Rollout stuck".to_owned(),
        ProblemKind::ReplicaFailure { reason } => {
            format!("Replicas failing: {}", sanitize_log_text(reason.clone()))
        }
        ProblemKind::Unavailable => "Unavailable".to_owned(),
    }
}

/// How the evidence behind a problem is, in words; `None` for live evidence, which needs no mark.
pub(super) fn evidence_note(freshness: Freshness, zone: ClockZone) -> Option<(PillTone, String)> {
    match freshness {
        Freshness::Live => None,
        Freshness::Stale { since } => Some((
            PillTone::Warn,
            format!("Stale since {}", format_hms(since, zone)),
        )),
        Freshness::Snapshot { at } => Some((
            PillTone::Idle,
            format!("Snapshot at {}", format_hms(at, zone)),
        )),
    }
}

/// Draws the table; a click on an object's name is put in `open`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    problems: &[Problem],
    open: &mut Option<Target>,
) {
    let mut columns = COLUMNS;
    // The column exists only when some problem is not worked out from live data (rule A2).
    if let Some(data) = columns.get_mut(DATA) {
        data.enabled = problems
            .iter()
            .any(|p| evidence_note(p.freshness, ctx.view.zone).is_some());
    }
    let spec = TableSpec {
        id: "problems-table",
        columns: &columns,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: problems.len(),
    };
    table::show(ui, &ctx.theme, &spec, &|_| false, &mut |ui, row, col| {
        if let Some(problem) = problems.get(row) {
            cell(ui, ctx, problem, col, open);
        }
    });
}

fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    problem: &Problem,
    col: usize,
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    match col {
        SEVERITY => {
            pill(
                ui,
                &p,
                severity_tone(problem.severity),
                severity_word(problem.severity),
            );
        }
        KIND => text_cell(ui, RichText::new(kind_label(&problem.kind)).color(p.ink)),
        OBJECT => {
            let object = &problem.object;
            let label = sanitize_log_text(format!("{}/{}", object.kind, object.name));
            let sub = sanitize_log_text(object.namespace.clone().unwrap_or_default());
            let target = crate::screens::events::link_for_object(object);
            crate::screens::events::object_cell(
                ui,
                &ctx.theme,
                &label,
                target.as_ref(),
                &sub,
                open,
            );
        }
        WHY => {
            let why = sanitize_log_text(problem.summary.clone());
            text_cell_response(ui, RichText::new(&why).color(p.ink_2));
        }
        SINCE => {
            let text = problem.since.map_or_else(
                || "not reported".to_owned(),
                |at| age_since(at, ctx.view.now),
            );
            text_cell(ui, RichText::new(text).color(p.ink_3));
        }
        DATA => {
            if let Some((tone, text)) = evidence_note(problem.freshness, ctx.view.zone) {
                pill(ui, &p, tone, &text);
            }
        }
        ASK => crate::jobs::ai_button(ui, &ctx.theme, &problem.object, true, true),
        _ => {}
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    // derived: design/mock/index.html "Needs attention" shows CrashLoopBackOff with "Ask why",
    // NotReady with "Node", Pending with "Events"; the engine's ProblemKind doc says CrashLoop is
    // a `CrashLoopBackOff` status and NodeNotReady a `Ready=False` node.
    #[test]
    fn the_pill_words_and_buttons_follow_the_mock() {
        assert_eq!(status_word(&ProblemKind::CrashLoop), "CrashLoopBackOff");
        assert_eq!(row_action(&ProblemKind::CrashLoop), RowAction::AskWhy);
        assert_eq!(status_word(&ProblemKind::NodeNotReady), "NotReady");
        assert_eq!(row_action(&ProblemKind::NodeNotReady), RowAction::Node);
        let pending = ProblemKind::Pending { reason: None };
        assert_eq!(status_word(&pending), "Pending");
        assert_eq!(row_action(&pending), RowAction::Events);
        assert_eq!(row_action(&ProblemKind::ImagePull), RowAction::Events);
    }
}
