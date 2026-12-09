//! The Problems screen's "By cause" and "One row each" views (Wave 37): the rows of
//! `kubecortex_api::sre::ProblemsView`, grouped by what they share or listed flat. The grouping,
//! the words and the count are the engine's; this draws them (rules A7, C5).

use super::list::{kind_label, severity_tone};
use crate::screens::events::{Target, link_for_object, object_cell};
use crate::screens::pill::{PillTone, pill};
use crate::screens::target_link;
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::sre::{Cause, Member, ProblemsView, Word, why_of};
use kubecortex_core::sre::IssueId;
use kubecortex_core::sre::{DetectorKind, GroupKind, WhatChanged};
use kubecortex_core::{ObjectRef, age_since, sanitize_log_text};
use std::collections::BTreeMap;
use std::time::SystemTime;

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

/// A cell of fixed width: it takes the whole `width` whatever it draws, so columns line up.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add(ui);
        },
    );
}

const SEVERITY: f32 = 104.0;
const OBJECT: f32 = 300.0;
const SINCE: f32 = 80.0;
/// Room for "Open issue" and "AI CLI" side by side.
const ACTION: f32 = 190.0;

fn issues_id() -> egui::Id {
    egui::Id::new("problems-open-issues")
}

/// Says, for this frame, which rows' objects an open SRE issue cites and which issue (the app
/// asks `Api::sre_issue_for` for each row's object). A row whose object is not here has no
/// "Open issue" (rule F7).
pub(crate) fn set_issues(ctx: &egui::Context, issues: BTreeMap<ObjectRef, IssueId>) {
    ctx.data_mut(|d| d.insert_temp(issues_id(), issues));
}

/// The open issue citing `object`, as the app said this frame.
fn issue_of(ctx: &egui::Context, object: &ObjectRef) -> Option<IssueId> {
    ctx.data(|d| d.get_temp::<BTreeMap<ObjectRef, IssueId>>(issues_id()))
        .and_then(|issues| issues.get(object).cloned())
}

/// The row's "Open issue" (the mock's `data-act="openissue"`): drawn only when an open issue
/// cites the row's object; a press asks the app to open that issue's page.
fn open_issue_button(ui: &mut Ui, ctx: &ContentCtx<'_>, object: &ObjectRef) {
    let Some(id) = issue_of(ui.ctx(), object) else {
        return;
    };
    let p = ctx.theme.palette;
    let button = egui::Button::new(RichText::new("Open issue").color(p.ink))
        .fill(p.sheet)
        .stroke(egui::Stroke::new(1.0, p.line_2))
        .corner_radius(egui::CornerRadius::same(ctx.theme.radii.m))
        .min_size(egui::vec2(0.0, ctx.theme.spacing.control_height));
    if ui
        .add(button)
        .on_hover_text("Open the SRE agent's issue about this object")
        .clicked()
    {
        crate::menu::ask(ui.ctx(), crate::menu::Ask::OpenIssue(id));
    }
}

/// Whether a problem began after the user last looked. With no time last looked (a first look at
/// the context) nothing is new, and a problem with no known start is never called new.
pub(super) fn is_new(view: &ProblemsView, member: Member, looked: Option<SystemTime>) -> bool {
    match (looked, view.since(member)) {
        (Some(looked), Some(since)) => since > looked,
        (None, _) | (_, None) => false,
    }
}

/// The small "New" chip beside an object or a cause.
fn new_chip(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    egui::Frame::new()
        .fill(p.accent_soft)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new("New").size(11.0).color(p.accent));
        });
}

/// What rows share, in the heading's words. Exhaustive over [`GroupKind`] (rule A3).
const fn grouped_by(kind: GroupKind) -> &'static str {
    match kind {
        GroupKind::Node => "same node",
        GroupKind::MissingReference => "same missing object",
        GroupKind::FailingDependency => "same failing dependency",
        GroupKind::Owner => "same owner",
    }
}

/// The heading's title. A node is called not ready only when a member is the node-down check.
fn title(view: &ProblemsView, cause: &Cause, shared: &kubecortex_api::sre::Shared) -> String {
    let subject = sanitize_log_text(shared.subject.clone());
    match shared.kind {
        GroupKind::Node => {
            let down = cause.members.iter().any(|m| match m {
                Member::Found(i) => view
                    .found
                    .get(*i)
                    .is_some_and(|f| f.detector == DetectorKind::NodeDown),
                Member::Problem(_) => false,
            });
            if down {
                format!("Node {subject} is not ready")
            } else {
                format!("Node {subject}")
            }
        }
        GroupKind::MissingReference => format!("Missing: {subject}"),
        GroupKind::FailingDependency => format!("Depends on {subject}, which is failing"),
        GroupKind::Owner => format!("Owner {subject}"),
    }
}

fn changed_lines(ui: &mut Ui, ctx: &ContentCtx<'_>, cause: &Cause, open: &mut Option<Target>) {
    let p = ctx.theme.palette;
    match &cause.changes {
        WhatChanged::NotRecorded { .. } => {}
        WhatChanged::NothingInWindow => {
            ui.label(
                RichText::new("What changed before: nothing in the window before it began.")
                    .color(p.ink_3),
            );
        }
        WhatChanged::Recorded(events) => {
            ui.label(RichText::new("What changed before:").color(p.ink_3));
            for e in events {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let revision = e
                        .revision
                        .as_deref()
                        .map_or_else(String::new, |r| format!(" {r}"));
                    let text =
                        sanitize_log_text(format!("{}: {}{}", e.source.label(), e.name, revision));
                    match link_for_object(&e.subject) {
                        Some(target) => {
                            if target_link(ui, &ctx.theme, &text, &target) {
                                *open = Some(target);
                            }
                        }
                        None => {
                            ui.label(RichText::new(text).color(p.ink_2));
                        }
                    }
                    ui.label(
                        RichText::new(format!("{} ago", age_since(e.at, ctx.view.now)))
                            .color(p.ink_3),
                    );
                });
            }
        }
    }
}

fn heading(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    (cause, new): (&Cause, bool),
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    // A problem that groups with nothing is its own cause: a heading naming its object, so every
    // row sits under a heading that counts it.
    let (name, by) = match &cause.shared {
        Some(shared) => (
            title(view, cause, shared),
            format!(" \u{b7} grouped by {}", grouped_by(shared.kind)),
        ),
        None => (
            cause
                .members
                .first()
                .and_then(|m| view.object(*m))
                .map_or_else(String::new, |o| {
                    sanitize_log_text(match &o.namespace {
                        Some(ns) => format!("{} {ns}/{}", o.kind, o.name),
                        None => format!("{} {}", o.kind, o.name),
                    })
                }),
            String::new(),
        ),
    };
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(name)
                        .font(crate::theme::semibold_font(13.0))
                        .color(p.ink),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {}{by}",
                        cause.members.len(),
                        if cause.members.len() == 1 {
                            "problem"
                        } else {
                            "problems"
                        },
                    ))
                    .color(p.ink_3),
                );
                if new {
                    new_chip(ui, ctx);
                }
            });
            changed_lines(ui, ctx, cause, open);
        });
}

fn row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    view: &ProblemsView,
    (member, new): (Member, bool),
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    let why_width = why_width(ui);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        cell(ui, SEVERITY, |ui| {
            if let Some(w) = word(view, member) {
                pill(ui, &p, tone(w), w.label());
            }
        });
        cell(ui, OBJECT, |ui| {
            if let Some(object) = view.object(member) {
                let detector = match member {
                    Member::Problem(i) => view.legacy.get(i).map(|x| kind_label(&x.kind)),
                    Member::Found(i) => view.found.get(i).map(|f| f.detector.label().to_owned()),
                };
                let label = sanitize_log_text(format!("{}/{}", object.kind, object.name));
                let mut sub = sanitize_log_text(object.namespace.clone().unwrap_or_default());
                if let Some(d) = detector {
                    if !sub.is_empty() {
                        sub.push_str(" \u{b7} ");
                    }
                    sub.push_str(&d);
                }
                let target = link_for_object(object);
                ui.horizontal(|ui| {
                    object_cell(ui, &ctx.theme, &label, target.as_ref(), &sub, open);
                    if new {
                        new_chip(ui, ctx);
                    }
                });
            }
        });
        cell(ui, why_width, |ui| {
            let why = match member {
                Member::Problem(i) => view.legacy.get(i).map(|x| x.summary.clone()),
                Member::Found(i) => view.found.get(i).map(why_of),
            };
            ui.label(RichText::new(sanitize_log_text(why.unwrap_or_default())).color(p.ink_2));
        });
        cell(ui, SINCE, |ui| {
            let text = view.since(member).map_or_else(
                || "not reported".to_owned(),
                |at| age_since(at, ctx.view.now),
            );
            ui.label(RichText::new(text).color(p.ink_3));
        });
        // "Open issue" only on a row whose object an open SRE issue cites (rule F7), then "AI
        // CLI", in the mock's order.
        if let Some(object) = view.object(member) {
            open_issue_button(ui, ctx, object);
            crate::jobs::ai_button(ui, &ctx.theme, object, true, true);
        }
    });
    ui.separator();
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn why_width(ui: &Ui) -> f32 {
    (ui.available_width() - SEVERITY - OBJECT - SINCE - ACTION - 40.0).max(160.0)
}

fn header(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let why = why_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (text, width) in [
            ("Severity", SEVERITY),
            ("Object", OBJECT),
            ("Why", why),
            ("Since", SINCE),
        ] {
            cell(ui, width, |ui| {
                ui.label(RichText::new(text).strong().color(p.ink_3));
            });
        }
    });
    ui.separator();
}

/// How many problems began after the user last looked.
pub(super) fn new_count(view: &ProblemsView, looked: Option<SystemTime>) -> usize {
    view.causes
        .iter()
        .flat_map(|c| c.members.iter())
        .filter(|m| is_new(view, **m, looked))
        .count()
}

/// Draws the rows in `mode`; a click on an object is put in `open`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (view, looked): (&ProblemsView, Option<SystemTime>),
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
    egui::ScrollArea::vertical()
        .id_salt("problems-causes")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            header(ui, ctx);
            match mode {
                Mode::OneEach => {
                    let mut all: Vec<Member> =
                        view.causes.iter().flat_map(|c| c.members.clone()).collect();
                    all.sort_by_key(|m| word(view, *m));
                    for m in all {
                        row(ui, ctx, view, (m, is_new(view, m, looked)), open);
                    }
                }
                Mode::ByCause => {
                    for cause in &view.causes {
                        let new = cause.members.iter().any(|m| is_new(view, *m, looked));
                        heading(ui, ctx, view, (cause, new), open);
                        for m in &cause.members {
                            row(ui, ctx, view, (*m, is_new(view, *m, looked)), open);
                        }
                    }
                }
            }
        });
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
