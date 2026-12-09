//! The Problems screen's "By cause" and "One row each" views (Wave 37): the rows of
//! `kubecortex_api::sre::ProblemsView`, grouped by what they share or listed flat. The grouping,
//! the words and the count are the engine's; this draws them (rules A7, C5).

use super::list::{kind_label, severity_tone};
use crate::screens::events::{Target, link_for_object, object_cell};
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::sre::{Cause, Member, ProblemsView, Word, why_of};
use kubecortex_core::sre::{GroupKind, WhatChanged};
use kubecortex_core::{age_since, sanitize_log_text};

const fn column(title: &'static str, width: Option<f32>, min_width: f32) -> Column {
    Column {
        title,
        width,
        min_width,
        right: false,
        enabled: true,
        optional: false,
    }
}

const COLUMNS: [Column; 6] = [
    column("Severity", Some(104.0), 104.0),
    column("Kind", Some(170.0), 170.0),
    column("Object", Some(270.0), 270.0),
    column("Why", None, 260.0),
    column("Since", Some(96.0), 96.0),
    // The row's "AI CLI" handoff, as on the plain list.
    column("", Some(96.0), 96.0),
];

/// Which view of the same rows is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Mode {
    /// Rows that share a cause sit together under it.
    #[default]
    ByCause,
    /// Every problem is one row, worst first.
    OneEach,
}

fn tone(word: Word) -> PillTone {
    match word {
        Word::Failing => severity_tone(kubecortex_core::Severity::Failing),
        Word::Stuck => severity_tone(kubecortex_core::Severity::Stuck),
        Word::AtRisk => PillTone::Idle,
    }
}

fn word(view: &ProblemsView, member: Member) -> Option<Word> {
    Some(match member {
        Member::Problem(i) => Word::of_problem(view.legacy.get(i)?),
        Member::Found(i) => kubecortex_api::sre::view::word_of(view.found.get(i)?.detector),
    })
}

/// What rows share, in two words. Exhaustive over [`GroupKind`] (rule A3).
const fn group_label(kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Node => "Same node",
        GroupKind::MissingReference => "Missing reference",
        GroupKind::FailingDependency => "Failing dependency",
        GroupKind::Owner => "Same owner",
    }
}

/// One row of the table: the line a cause that rows share starts with, or a problem.
#[derive(Debug, Clone, Copy)]
enum Line {
    /// `view.causes[i]`, shared by more than one row.
    Cause(usize),
    /// One problem.
    Row(Member),
}

fn heading_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, cause: &Cause, col: usize) {
    let p = ctx.theme.palette;
    let Some(shared) = &cause.shared else {
        return;
    };
    match col {
        0 => {
            pill(ui, &p, PillTone::Idle, &cause.members.len().to_string());
        }
        1 => text_cell(
            ui,
            RichText::new(group_label(shared.kind))
                .strong()
                .color(p.ink),
        ),
        2 => text_cell(
            ui,
            RichText::new(sanitize_log_text(shared.subject.clone()))
                .strong()
                .color(p.ink),
        ),
        3 => {
            let text = changed_line(ctx, cause).unwrap_or_else(|| {
                format!(
                    "{} {} this",
                    cause.members.len(),
                    if cause.members.len() == 1 {
                        "problem shares"
                    } else {
                        "problems share"
                    }
                )
            });
            text_cell_response(ui, RichText::new(text).color(p.ink_3));
        }
        _ => {}
    }
}

fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    member: Member,
    col: usize,
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    match col {
        0 => {
            if let Some(w) = word(view, member) {
                pill(ui, &p, tone(w), w.label());
            }
        }
        1 => {
            let text = match member {
                Member::Problem(i) => view.legacy.get(i).map(|x| kind_label(&x.kind)),
                Member::Found(i) => view.found.get(i).map(|f| f.detector.label().to_owned()),
            };
            text_cell(ui, RichText::new(text.unwrap_or_default()).color(p.ink));
        }
        2 => {
            if let Some(object) = view.object(member) {
                let label = sanitize_log_text(format!("{}/{}", object.kind, object.name));
                let sub = sanitize_log_text(object.namespace.clone().unwrap_or_default());
                let target = link_for_object(object);
                object_cell(ui, &ctx.theme, &label, target.as_ref(), &sub, open);
            }
        }
        3 => {
            let why = match member {
                Member::Problem(i) => view.legacy.get(i).map(|x| x.summary.clone()),
                Member::Found(i) => view.found.get(i).map(why_of),
            };
            text_cell_response(
                ui,
                RichText::new(sanitize_log_text(why.unwrap_or_default())).color(p.ink_2),
            );
        }
        4 => {
            let text = view.since(member).map_or_else(
                || "not reported".to_owned(),
                |at| age_since(at, ctx.view.now),
            );
            text_cell(ui, RichText::new(text).color(p.ink_3));
        }
        5 => {
            if let Some(object) = view.object(member) {
                crate::jobs::ai_button(ui, &ctx.theme, object, true, true);
            }
        }
        _ => {}
    }
}

fn table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    lines: &[Line],
    open: &mut Option<Target>,
) {
    let spec = TableSpec {
        id: "problems-causes",
        columns: &COLUMNS,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: lines.len(),
    };
    table::show(
        ui,
        &ctx.theme,
        &spec,
        &|_| false,
        &mut |ui, row, col| match lines.get(row) {
            Some(Line::Row(member)) => cell(ui, ctx, view, *member, col, open),
            Some(Line::Cause(i)) => {
                if let Some(cause) = view.causes.get(*i) {
                    heading_cell(ui, ctx, cause, col);
                }
            }
            None => {}
        },
    );
}

/// What changed before a cause, in one line; `None` when no source was read (said once above).
fn changed_line(ctx: &ContentCtx<'_>, cause: &Cause) -> Option<String> {
    match &cause.changes {
        WhatChanged::NotRecorded { .. } => None,
        WhatChanged::NothingInWindow => {
            Some("Nothing changed in the window before it began.".to_owned())
        }
        WhatChanged::Recorded(events) => {
            let list: Vec<String> = events
                .iter()
                .map(|e| {
                    let revision = e
                        .revision
                        .as_deref()
                        .map_or_else(String::new, |r| format!(" {r}"));
                    format!(
                        "{} {}{} {} ago",
                        e.source.label(),
                        sanitize_log_text(e.name.clone()),
                        sanitize_log_text(revision),
                        age_since(e.at, ctx.view.now)
                    )
                })
                .collect();
            Some(format!("Before: {}.", list.join("; ")))
        }
    }
}

/// Draws the rows in `mode`; a click on an object is put in `open`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    mode: Mode,
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    if let Some(reason) = view.causes.iter().find_map(|c| match &c.changes {
        WhatChanged::NotRecorded { reason } => Some(reason),
        WhatChanged::Recorded(_) | WhatChanged::NothingInWindow => None,
    }) {
        ui.label(
            RichText::new(format!(
                "What changed before each problem: not recorded ({}).",
                sanitize_log_text(reason.clone())
            ))
            .color(p.ink_3),
        );
        ui.add_space(8.0);
    }
    let mut lines = Vec::new();
    match mode {
        Mode::OneEach => {
            let mut all: Vec<Member> = view.causes.iter().flat_map(|c| c.members.clone()).collect();
            all.sort_by_key(|m| word(view, *m));
            lines.extend(all.into_iter().map(Line::Row));
        }
        Mode::ByCause => {
            for (n, cause) in view.causes.iter().enumerate() {
                if cause.shared.is_some() {
                    lines.push(Line::Cause(n));
                }
                lines.extend(cause.members.iter().copied().map(Line::Row));
            }
        }
    }
    table(ui, ctx, view, &lines, open);
}

/// The one compact line for checks that could not run or could not read everything, with the
/// detail one click away (rule: no error banners).
pub(super) fn unchecked_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    extra: &[String],
) {
    if view.unchecked.is_empty() && extra.is_empty() {
        return;
    }
    let p = ctx.theme.palette;
    let n = view.unchecked.len();
    let head = if n == 0 {
        "Some reads were partial".to_owned()
    } else {
        format!(
            "{n} {} could not run",
            if n == 1 { "check" } else { "checks" }
        )
    };
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "{head} ({} of {} ran). Details",
            view.ran.0, view.ran.1
        ))
        .color(p.ink_3),
    )
    .id_salt("problems-unchecked")
    .show(ui, |ui| {
        for u in &view.unchecked {
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    u.detector.label(),
                    sanitize_log_text(u.why.join("; "))
                ))
                .color(p.ink_2),
            );
        }
        for line in extra {
            ui.label(RichText::new(sanitize_log_text(line.clone())).color(p.ink_2));
        }
    });
    ui.add_space(8.0);
}
