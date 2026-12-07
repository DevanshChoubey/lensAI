//! The Argo CD application page (`#screen=argo-app` in `design/mock/index.html`): the side pane
//! of a row on the `GitOps` applications list, and the same pane expanded. Wave 29 redraw: the
//! header's chips and actions, the facts, the issues band (what happened, what to do, the
//! controller's text under "Error details"), and the Tree, Changes and Activity tabs (the tabs
//! live in `argo_page_tree` and `argo_page_activity`).
//!
//! Every write is an [`OpsAsk`] pushed to the app, which confirms it through the Api. Nothing is
//! computed here: issues, activity and the chain come from `kubecortex_core` (rule C5).

use super::a11;
use super::argo::destination;
use super::argo_page_activity;
use super::argo_page_tree;
use super::common;
use super::{OpsAsk, OpsFeed, OpsRequest, Out, PageState, more, words};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use crate::theme;
use egui::{Frame, Margin, RichText, Sense, Stroke, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoHealth, AutoSync, FoundBy, Issue, IssueLevel, OperationPhase,
    OperatorFamily, QueryResult, Reported, app_issues,
};
use std::time::SystemTime;

const ICON: &str = egui_phosphor::regular::GIT_BRANCH;

/// The icon of Refresh.
pub(super) const ICON_REFRESH: &str = egui_phosphor::regular::ARROWS_CLOCKWISE;

/// The icon of Sync (the arrows the list and the header share).
pub(super) const ICON_SYNC: &str = egui_phosphor::regular::ARROWS_CLOCKWISE;

/// The widest one header action may take (the head's row wraps the rest).
const SLOT_WIDTH: f32 = 150.0;

/// How many issues the band lists before "+N more".
const ISSUES_SHOWN: usize = 2;

/// Why Terminate is off when nothing runs (the hover reason).
pub(super) const NOTHING_RUNS: &str = "No operation is running";

/// Why a change is off while the Application is deleted.
pub(super) const DELETING: &str = "Not while the application is being deleted";

/// Draws the pane of `app`, or the page when `expanded`.
pub(super) fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (app, detail): (&ArgoAppRow, Option<&QueryResult<ArgoAppDetail>>),
    (expanded, tab, page): (bool, &mut usize, &mut PageState),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    follow(ui, &app.name, page);
    if expanded {
        page_head(ui, ctx, feed, app, out);
    } else {
        head(ui, ctx, feed, (app, expanded), out);
    }
    common::section(ui, &theme, |ui| facts_block(ui, ctx, app, expanded));
    if let Some(detail) = common::detail_value(ui, &theme, detail, "application") {
        if issues(ui, ctx, detail, page) {
            *tab = 1;
        }
        common::tabs(ui, &theme, &["Tree", "Changes", "Activity"], tab);
        match *tab {
            1 => argo_page_activity::changes(ui, ctx, feed, (app, detail), (page, expanded), out),
            2 => argo_page_activity::activity(ui, ctx, feed, (app, detail), out),
            _ => argo_page_tree::tree(ui, ctx, feed, (app, detail), (page, expanded), out),
        }
    }
    let what = (OperatorFamily::ArgoCd.group(), "Application");
    more::custom(
        ui,
        ctx,
        feed,
        what,
        (app.namespace.as_deref(), &app.name),
        &[],
    );
}

/// Forgets the ticks and the open issue when the pane shows another Application: they were the
/// last one's. The name it last showed is kept in the frame's memory.
fn follow(ui: &mut Ui, name: &str, page: &mut PageState) {
    let id = egui::Id::new("argo-page-app");
    let last: Option<String> = ui.data(|d| d.get_temp(id));
    if last.as_deref() != Some(name) {
        page.ticks.clear();
        page.issue = None;
        page.all_issues = false;
        page.raw = false;
        page.focus = None;
        ui.data_mut(|d| d.insert_temp(id, name.to_owned()));
    }
}

/// The header's health chip. The controller's value as it is; a health the Application does not
/// record is "not recorded", never a value of ours.
pub(super) fn health_chip(health: &Reported<ArgoHealth>) -> (PillTone, String) {
    match health {
        Reported::Absent => (PillTone::Idle, "not recorded".to_owned()),
        Reported::Value(_) | Reported::Unsupported { .. } => words::health(health),
    }
}

/// One header action, bounded in width so that its reason (when it is off) wraps under it and
/// the row keeps its buttons in view.
fn slot<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.set_max_width(SLOT_WIDTH);
        add(ui)
    })
    .inner
}

/// The header's actions: Refresh, Hard refresh, Terminate (only while an operation runs),
/// Suspend or Enable auto-sync, and Sync. While the Application is deleted, Sync and auto-sync
/// are off, each with its reason.
fn actions(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, expanded): (&ArgoAppRow, bool),
    out: &mut Vec<Out>,
) {
    // The head's own row wraps its buttons (`head_row`), so they are drawn straight into it.
    reads(ui, ctx, feed, app, out);
    writes(ui, ctx, feed, (app, expanded), out);
}

/// The buttons that read or stop: Refresh, Hard refresh and Terminate.
fn reads(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    app: &ArgoAppRow,
    out: &mut Vec<Out>,
) {
    let (ns, target) = target_of(app);
    let running = app.operation_phase == Reported::Value(OperationPhase::Running);
    let refresh = action(
        ChangeKind::ArgoRefresh,
        target,
        (ICON_REFRESH, "Refresh"),
        false,
    );
    send(ui, ctx, feed, &refresh, out, || OpsAsk::ArgoRefresh {
        namespace: ns.clone(),
        name: app.name.clone(),
        hard: false,
    });
    let hard = action(
        ChangeKind::ArgoRefresh,
        target,
        (egui_phosphor::regular::BROOM, "Hard refresh"),
        false,
    );
    send(ui, ctx, feed, &hard, out, || OpsAsk::ArgoRefresh {
        namespace: ns.clone(),
        name: app.name.clone(),
        hard: true,
    });
    let terminate = action(
        ChangeKind::ArgoTerminate,
        target,
        (egui_phosphor::regular::STOP, "Terminate"),
        false,
    );
    if running {
        send(ui, ctx, feed, &terminate, out, || OpsAsk::ArgoTerminate {
            namespace: ns.clone(),
            name: app.name.clone(),
        });
    } else {
        slot(ui, |ui| {
            disabled(ui, ctx, terminate.button, NOTHING_RUNS, false);
        });
    }
}

/// The buttons that change: auto-sync (suspend or enable) and Sync, both off while deleting.
fn writes(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, expanded): (&ArgoAppRow, bool),
    out: &mut Vec<Out>,
) {
    let (ns, target) = target_of(app);
    let deleting = app.deleting.is_some();
    let auto = matches!(app.policy, AutoSync::Automated { .. });
    let (icon, label, on) = if auto {
        (egui_phosphor::regular::PAUSE, "Suspend auto-sync", false)
    } else {
        (egui_phosphor::regular::PLAY, "Enable auto-sync", true)
    };
    let policy = action(ChangeKind::ArgoAutoSync, target, (icon, label), false);
    if deleting {
        slot(ui, |ui| disabled(ui, ctx, policy.button, DELETING, true));
    } else {
        send(ui, ctx, feed, &policy, out, || OpsAsk::ArgoAutoSync {
            namespace: ns.clone(),
            name: app.name.clone(),
            on,
        });
    }
    let sync = action(ChangeKind::ArgoSync, target, (ICON_SYNC, "Sync"), expanded);
    if deleting {
        slot(ui, |ui| disabled(ui, ctx, sync.button, DELETING, true));
    } else {
        send(ui, ctx, feed, &sync, out, || OpsAsk::ArgoSync {
            namespace: ns.clone(),
            name: app.name.clone(),
        });
    }
}

/// The namespace (as an owned string) and the object an action on `app` names.
fn target_of(app: &ArgoAppRow) -> (String, (Option<&str>, &str, &str)) {
    let ns = app.namespace.clone().unwrap_or_default();
    let target = (app.namespace.as_deref(), "Application", app.name.as_str());
    (ns, target)
}

/// An action on the Application, with its button.
fn action<'a>(
    kind: ChangeKind,
    target: (Option<&'a str>, &'a str, &'a str),
    button: (&'a str, &'a str),
    primary: bool,
) -> a11::Action<'a> {
    a11::Action {
        kind,
        target,
        button,
        primary,
    }
}

/// Draws `action` in its slot; when the gate allows it and it is clicked, asks for `ask`.
fn send(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    action: &a11::Action<'_>,
    out: &mut Vec<Out>,
    ask: impl FnOnce() -> OpsAsk,
) {
    if slot(ui, |ui| a11::action(ui, ctx, feed, action)) {
        out.push(Out::Ops(OpsRequest::Confirm(ask())));
    }
}

/// A button that is off: its reason is the hover text, and, when `show`, a line under it.
pub(super) fn disabled(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    button: (&str, &str),
    reason: &str,
    show: bool,
) {
    let theme = ctx.theme;
    ui.vertical(|ui| {
        ui.add_enabled_ui(false, |ui| common::button(ui, &theme, button, false))
            .response
            .on_disabled_hover_text(reason);
        if show {
            ui.add(
                egui::Label::new(RichText::new(reason).size(12.0).color(theme.palette.ink_3))
                    .wrap(),
            );
        }
    });
}

/// The header of the side pane: the icon, the kind and name, the chips and the actions.
fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, expanded): (&ArgoAppRow, bool),
    out: &mut Vec<Out>,
) {
    let ns = app.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (ICON, &format!("Application in {ns}"), &app.name),
        |ui| chips(ui, ctx, app),
        |ui| actions(ui, ctx, feed, (app, expanded), out),
    );
}

/// The expanded page's header, as the mock's `header()`: the Application's name on the left and
/// its actions on the right of the same row, then the chips. The pane's own bar sits above it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn page_head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    app: &ArgoAppRow,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let ns = app.namespace.as_deref().unwrap_or("");
    let context = ctx.context().map_or("this context", |c| c.name.as_str());
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 4,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    common::muted(ui, &theme, &format!("Application in {ns} on {context}"));
                    ui.add(
                        egui::Label::new(
                            RichText::new(&app.name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
                // The actions sit at the right edge. The room they take is the width drawn last
                // frame (none the first time), so they are placed after the title's room.
                let id = egui::Id::new("argo-page-actions-width");
                let taken: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
                ui.add_space((ui.available_width() - taken).max(0.0));
                let used = ui
                    .scope(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                            actions(ui, ctx, feed, (app, true), out);
                        });
                    })
                    .response
                    .rect
                    .width();
                ui.data_mut(|d| d.insert_temp(id, used));
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                chips(ui, ctx, app);
            });
        });
}

/// The chips of the header: the health and sync the controller reports, the owner, and the
/// deletion, each with the words that say where it comes from.
fn chips(ui: &mut Ui, ctx: &ContentCtx<'_>, app: &ArgoAppRow) {
    let theme = ctx.theme;
    let p = theme.palette;
    let (t, l) = health_chip(&app.health);
    pill(ui, &p, t, &l);
    let (t, l) = words::sync(&app.sync);
    pill(ui, &p, t, &l);
    common::muted(ui, &theme, "Argo CD · as reported by the controller");
    if let Some(owner) = &app.owner_set {
        common::muted(ui, &theme, &format!("Generated by ApplicationSet {owner}"));
    }
    if let Some(deleting) = &app.deleting {
        let held = if deleting.finalizers.is_empty() {
            "no finalizer listed".to_owned()
        } else {
            deleting.finalizers.join(", ")
        };
        let since = common::ago(Some(deleting.since), ctx.view.now, "");
        pill(ui, &p, PillTone::Warn, "Deleting");
        common::muted(
            ui,
            &theme,
            &format!("Deleting since {since}, held by finalizer {held}"),
        );
    }
}

/// The facts: one compact line on the page (the mock's `.w29facts`, Last sync on the next line),
/// one column in the side pane.
fn facts_block(ui: &mut Ui, ctx: &ContentCtx<'_>, app: &ArgoAppRow, expanded: bool) {
    let theme = ctx.theme;
    let facts = facts(ctx, app);
    if expanded {
        let (line, last) = facts.split_at(facts.len().saturating_sub(1));
        for row in [line, last] {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(18.0, 4.0);
                for (label, value) in row {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new(*label).color(theme.palette.ink_3));
                        ui.add(
                            egui::Label::new(RichText::new(value).color(theme.palette.ink)).wrap(),
                        );
                    });
                }
            });
        }
    } else {
        common::facts(ui, &theme, "argo", &facts);
    }
}

fn facts(ctx: &ContentCtx<'_>, a: &ArgoAppRow) -> Vec<(&'static str, String)> {
    let not_set = || "not set".to_owned();
    let source = a.source.as_ref().map_or_else(not_set, |s| {
        let at = s.path.as_ref().or(s.chart.as_ref());
        let branch = s.target_revision.as_deref().unwrap_or("HEAD");
        match at {
            Some(path) => format!("{}, {branch}, path {path}", s.repo_url),
            None => format!("{}, {branch}", s.repo_url),
        }
    });
    let policy = match a.policy {
        AutoSync::Manual => "Manual".to_owned(),
        AutoSync::Automated { prune, self_heal } => format!(
            "Automated{}{}",
            if prune { ", prune" } else { "" },
            if self_heal { ", self heal" } else { "" }
        ),
    };
    let revision = match (&a.git_revision, &a.live_revision) {
        (Some(git), Some(live)) if git != live => format!("{git} · live {live}"),
        (Some(git), _) => git.clone(),
        (None, Some(live)) => format!("live {live}"),
        (None, None) => not_set(),
    };
    vec![
        ("Project", a.project.clone().unwrap_or_else(not_set)),
        ("Source", source),
        ("Destination", destination(a)),
        ("Policy", policy),
        ("Revision", revision),
        ("Last sync", last_sync(a, ctx.view.now)),
    ]
}

/// The last operation in words: its outcome and how long ago it finished.
fn last_sync(a: &ArgoAppRow, now: SystemTime) -> String {
    let outcome = match &a.operation_phase {
        Reported::Absent => return "never".to_owned(),
        Reported::Unsupported { reason } => return format!("Unsupported: {reason}"),
        Reported::Value(OperationPhase::Running) => "Running",
        Reported::Value(OperationPhase::Terminating) => "Terminating",
        Reported::Value(OperationPhase::Succeeded) => "Succeeded",
        Reported::Value(OperationPhase::Failed) => "Failed",
        Reported::Value(OperationPhase::Error) => "Error",
    };
    match a.last_sync {
        Some(at) => format!("{outcome} {}", common::ago(Some(at), now, "")),
        None => outcome.to_owned(),
    }
}

/// The issues band: at most two lines, then "+N more"; a line opens its details under the band.
/// The issues band. Returns whether the open issue's "Review changes" was pressed: the page
/// then shows the Changes tab with that resource first (the mock's `w29jump`).
fn issues(ui: &mut Ui, ctx: &ContentCtx<'_>, detail: &ArgoAppDetail, page: &mut PageState) -> bool {
    let all = app_issues(detail);
    if all.is_empty() {
        page.issue = None;
        return false;
    }
    let theme = ctx.theme;
    let shown = if page.all_issues {
        all.len()
    } else {
        all.len().min(ISSUES_SHOWN)
    };
    common::section(ui, &theme, |ui| {
        for (i, issue) in all.iter().enumerate().take(shown) {
            let open = page.issue == Some(i);
            if issue_line(ui, ctx, issue, open) {
                page.issue = if open { None } else { Some(i) };
                page.raw = false;
            }
        }
        if all.len() > ISSUES_SHOWN {
            let label = if page.all_issues {
                "Show fewer".to_owned()
            } else {
                format!("+{} more", all.len() - ISSUES_SHOWN)
            };
            if ui.link(label).clicked() {
                page.all_issues = !page.all_issues;
            }
        }
    });
    let Some(issue) = page.issue.and_then(|i| all.get(i)) else {
        return false;
    };
    // Every issue can jump to Changes; one about a declared resource puts it first there.
    let declared = issue.object.as_ref().filter(|object| {
        detail
            .resources
            .iter()
            .any(|r| format!("{} {}", r.kind, r.name) == **object)
    });
    if issue_details(ui, ctx, issue, &mut page.raw) {
        page.focus = declared.cloned();
        return true;
    }
    false
}

/// One issue line; true when it was clicked.
fn issue_line(ui: &mut Ui, ctx: &ContentCtx<'_>, issue: &Issue, open: bool) -> bool {
    let p = ctx.theme.palette;
    let tone = match issue.level {
        IssueLevel::Failed | IssueLevel::Failing => PillTone::Bad,
        IssueLevel::Warning => PillTone::Warn,
    };
    let stroke = if open { p.accent } else { p.line };
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(egui::CornerRadius::same(ctx.theme.radii.m))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pill(ui, &p, tone, issue.level.label());
                ui.add(egui::Label::new(RichText::new(&issue.title).color(p.ink)).wrap());
                if let Some(object) = &issue.object {
                    common::muted(ui, &ctx.theme, object);
                }
                if issue.found_by == FoundBy::KubeCortex {
                    found_by_marker(ui, ctx);
                }
            });
        })
        .response
        .interact(Sense::click())
        .clicked()
}

/// The marker of an issue KubeCortex AI read from the status, never a controller's verdict.
fn found_by_marker(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    ui.label(
        RichText::new("Found by KubeCortex AI")
            .size(12.0)
            .color(p.info),
    )
    .on_hover_text("Our reading of the status and events, not something the controller reported");
}

/// The open issue: what happened, what to do, and the controller's text under "Error details".
/// The open issue: what happened, what to do, the controller's text, and "Review changes".
/// Returns whether "Review changes" was pressed.
fn issue_details(ui: &mut Ui, ctx: &ContentCtx<'_>, issue: &Issue, raw: &mut bool) -> bool {
    let theme = ctx.theme;
    let mut review = false;
    common::section(ui, &theme, |ui| {
        if issue.found_by == FoundBy::KubeCortex {
            found_by_marker(ui, ctx);
        }
        common::line(ui, &theme, &issue.what_happened);
        common::line(ui, &theme, &issue.what_to_do);
        if common::button(
            ui,
            &theme,
            (egui_phosphor::regular::GIT_DIFF, "Review changes"),
            false,
        ) {
            review = true;
        }
        if let Some(message) = &issue.controller_message {
            let label = if *raw {
                "Hide error details"
            } else {
                "Error details"
            };
            if common::button(
                ui,
                &theme,
                (egui_phosphor::regular::CARET_RIGHT, label),
                false,
            ) {
                *raw = !*raw;
            }
            if *raw {
                ui.add(
                    egui::Label::new(
                        RichText::new(message)
                            .monospace()
                            .size(12.0)
                            .color(theme.palette.ink_2),
                    )
                    .wrap(),
                );
            }
        }
    });
    review
}
