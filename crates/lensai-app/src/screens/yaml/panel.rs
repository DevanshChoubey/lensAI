//! The right pane of Edit YAML (`.pane + .pane` in `design/mock/index.html`): the notice for the
//! dry run, What changes (or Cluster now and your edit after a conflict), Checks and the closing
//! note. Every word about the object, every check and every tone is the plan's (rule C5); this
//! file only lays them out.

use super::state::{Editor, Load, Prepare};
use crate::screens::pill::{PillTone, pill};
use crate::theme::{self, Theme};
use egui::{
    Align, Button, CornerRadius, FontId, Frame, Label, Layout, Margin, RichText, ScrollArea,
    Stroke, Ui, vec2,
};
use lensai_api::ApplyPlan;
use lensai_core::{ApplyCheck, ApplyConflict, DryRun, FieldChange, Tone};

/// The most characters two values may have together to share a line.
const SHORT: usize = 24;

/// The most characters a value may have to fit a column of the three column table.
const SHORT_COLUMN: usize = 9;

/// What the user pressed in the pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelAction {
    /// "Reload, keep my edits".
    Reload,
    /// "Discard my edits".
    Discard,
}

/// How a notice or a badge reads (`.notice`, `.notice.bad`, `.badge.ok` ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Info,
    Ok,
    Warn,
    Bad,
    Accent,
}

impl Look {
    /// (ink, soft background).
    fn colors(self, theme: &Theme) -> (egui::Color32, egui::Color32) {
        let p = theme.palette;
        match self {
            Self::Info => (p.info, p.info_soft),
            Self::Ok => (p.ok, p.ok_soft),
            Self::Warn => (p.warn, p.warn_soft),
            Self::Bad => (p.bad, p.bad_soft),
            Self::Accent => (p.accent, p.accent_soft),
        }
    }
}

/// Draws the pane and says which of its buttons was pressed.
pub(super) fn show(ui: &mut Ui, theme: &Theme, editor: &Editor) -> Option<PanelAction> {
    let mut action = None;
    ScrollArea::vertical()
        .id_salt("yaml-panel")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                    action = body(ui, theme, editor);
                });
        });
    action
}

fn body(ui: &mut Ui, theme: &Theme, editor: &Editor) -> Option<PanelAction> {
    if let Some(banner) = &editor.banner {
        notice(ui, theme, Look::Info, None, banner);
    }
    if editor.warned {
        notice(
            ui,
            theme,
            Look::Warn,
            Some("Unapplied edits"),
            "Closing now loses your edits. Press Esc again to close, or keep editing.",
        );
    }
    match &editor.load {
        Load::Loading(_) => {
            notice(
                ui,
                theme,
                Look::Info,
                None,
                "Reading the object from the cluster.",
            );
            return None;
        }
        Load::Failed(why) => {
            notice(ui, theme, Look::Bad, Some("Could not read the object"), why);
            return None;
        }
        Load::Unsupported(why) => {
            notice(ui, theme, Look::Warn, Some("Not supported"), why);
            return None;
        }
        Load::Ready => {}
    }
    let mut action = None;
    let plan = editor.plan();
    // A conflict keeps its own checks: when it was found at confirm the plan is gone, and the
    // mock still lists "Out of date" and "Owned by Helm" beside both versions.
    let mut listed: Option<&[ApplyCheck]> = plan.map(ApplyPlan::checks);
    if let Some((opened, conflict)) = editor.conflict() {
        conflict_notice(ui, theme, editor, opened, conflict);
        action = conflict_table(ui, theme, conflict);
        listed = Some(&conflict.checks);
    } else {
        dry_run_notice(ui, theme, editor, plan);
        if let Some(plan) = plan {
            changes(ui, theme, plan);
        }
    }
    if let Some(list) = listed {
        checks(ui, theme, list);
    }
    ui.add_space(10.0);
    notice(
        ui,
        theme,
        Look::Info,
        None,
        "If the object changes before you apply, the apply stops with a conflict and shows both \
         versions. It never overwrites a newer version silently.",
    );
    action
}

/// The notice that opens the pane: what the dry run said, or why there is none yet.
fn dry_run_notice(ui: &mut Ui, theme: &Theme, editor: &Editor, plan: Option<&ApplyPlan>) {
    if matches!(editor.prepare, Prepare::Running(_)) {
        notice(
            ui,
            theme,
            Look::Info,
            Some("Dry run running"),
            "Asking the cluster. Nothing is applied.",
        );
        return;
    }
    if let Prepare::Failed(why) = &editor.prepare {
        notice(ui, theme, Look::Bad, Some("The dry run did not run"), why);
        return;
    }
    if let Prepare::Unsupported(why) = &editor.prepare {
        notice(ui, theme, Look::Warn, Some("Not supported"), why);
        return;
    }
    let Some(plan) = plan else {
        no_plan_notice(ui, theme, editor);
        return;
    };
    plan_notice(ui, theme, plan);
}

/// The notice when there is no plan: waiting for the confirmation, or nothing checked yet.
fn no_plan_notice(ui: &mut Ui, theme: &Theme, editor: &Editor) {
    if editor.is_confirming() {
        notice(
            ui,
            theme,
            Look::Info,
            Some("Waiting for your confirmation"),
            "The apply confirmation is open. Nothing has been sent; closing it keeps the dry run \
             you checked.",
        );
        return;
    }
    notice(
        ui,
        theme,
        Look::Info,
        Some("Not checked yet"),
        "Press Dry run (Ctrl+Enter) to ask the cluster whether it accepts this text. Nothing is \
         sent until you do, and nothing is applied until you confirm.",
    );
}

/// The notice for a plan: not valid YAML, or what the server's dry run said.
fn plan_notice(ui: &mut Ui, theme: &Theme, plan: &ApplyPlan) {
    if let Some(ApplyCheck::Invalid { line, message }) = plan
        .checks()
        .iter()
        .find(|c| matches!(c, ApplyCheck::Invalid { .. }))
    {
        let place = line.map_or_else(String::new, |l| format!("Line {l}: "));
        notice(
            ui,
            theme,
            Look::Bad,
            Some("Not valid YAML"),
            &format!(
                "{place}{} Fix it before a dry run; nothing was sent to the cluster.",
                sentence(message)
            ),
        );
        return;
    }
    match plan.dry_run() {
        DryRun::Accepted { summary } => {
            let how = match plan.compared() {
                lensai_core::Compared::ServerResult => "",
                lensai_core::Compared::YourEdit => {
                    " Compared with your edit, not the server's result."
                }
            };
            notice(
                ui,
                theme,
                Look::Ok,
                Some("Server dry run passed"),
                &format!("{summary}{how}"),
            );
        }
        DryRun::Rejected(error) => notice(
            ui,
            theme,
            Look::Bad,
            Some("Server dry run rejected"),
            &format!(
                "The cluster refused the change: {} Nothing was applied.",
                sentence(&error.message)
            ),
        ),
        DryRun::NotOffered { reason } => {
            notice(ui, theme, Look::Warn, Some("No dry run"), reason);
        }
    }
}

fn conflict_notice(ui: &mut Ui, theme: &Theme, editor: &Editor, opened: &str, c: &ApplyConflict) {
    notice(
        ui,
        theme,
        Look::Bad,
        Some(&format!(
            "Conflict: the {} changed since you opened it",
            editor.target().kind.as_str()
        )),
        &format!(
            "You opened resourceVersion {opened}; the cluster now has {}. Nothing was applied. \
             Both versions are below.",
            c.now_version
        ),
    );
}

/// "Cluster now and your edit" with the two buttons of the conflict view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn conflict_table(ui: &mut Ui, theme: &Theme, conflict: &ApplyConflict) -> Option<PanelAction> {
    heading(ui, theme, "Cluster now and your edit", 0.0);
    let cells = |change: &FieldChange| {
        (
            value(change.before.as_deref(), "(not set)").to_owned(),
            value(change.after.as_deref(), "(removed)").to_owned(),
        )
    };
    let short = conflict.changes_now.iter().all(|change| {
        let (before, after) = cells(change);
        before.len().max(after.len()) <= SHORT_COLUMN
    });
    if short {
        // The mock's three columns.
        let width = ui.available_width();
        let widths = [width * 0.46, width * 0.27, width * 0.27];
        row(
            ui,
            theme,
            widths,
            [
                Cell::Head("Field"),
                Cell::Head("Cluster now"),
                Cell::Head("Your edit"),
            ],
        );
        for change in &conflict.changes_now {
            let (before, after) = cells(change);
            row(
                ui,
                theme,
                widths,
                [
                    Cell::Path(&change.path),
                    Cell::Badge(&before, Look::Warn),
                    Cell::Badge(&after, Look::Accent),
                ],
            );
        }
    } else {
        // A value too long for a column (an image reference) gets the pane's width.
        for change in &conflict.changes_now {
            let (before, after) = cells(change);
            let p = theme.palette;
            ui.add(
                Label::new(
                    RichText::new(&change.path)
                        .font(FontId::monospace(12.0))
                        .color(p.ink),
                )
                .wrap(),
            );
            for (name, text, look) in [
                ("Cluster now", &before, Look::Warn),
                ("Your edit", &after, Look::Accent),
            ] {
                ui.label(RichText::new(name).size(11.0).color(p.ink_3));
                badge(ui, theme, text, look);
            }
            ui.add_space(6.0);
        }
    }
    ui.add_space(8.0);
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if button(ui, theme, "Reload, keep my edits") {
            action = Some(PanelAction::Reload);
        }
        if button(ui, theme, "Discard my edits") {
            action = Some(PanelAction::Discard);
        }
    });
    action
}

/// `text` as a sentence: one full stop at the end, however the cluster ended its message.
fn sentence(text: &str) -> String {
    let text = text.trim_end();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

fn value<'a>(v: Option<&'a str>, none: &'a str) -> &'a str {
    v.unwrap_or(none)
}

fn changes(ui: &mut Ui, theme: &Theme, plan: &ApplyPlan) {
    let list: &[FieldChange] = plan.changes();
    if list.is_empty() {
        return;
    }
    heading(ui, theme, "What changes", 0.0);
    for change in list {
        change_row(ui, theme, change);
    }
    if plan.changes_truncated() {
        ui.label(
            RichText::new(format!(
                "Only the first {} changed fields are listed; the Diff view shows every line.",
                list.len()
            ))
            .size(12.0)
            .color(theme.palette.ink_3),
        );
    }
}

fn change_row(ui: &mut Ui, theme: &Theme, change: &FieldChange) {
    let p = theme.palette;
    ui.add(
        Label::new(
            RichText::new(&change.path)
                .font(FontId::monospace(12.0))
                .color(p.ink),
        )
        .wrap(),
    );
    let before = value(change.before.as_deref(), "(not set)");
    let after = value(change.after.as_deref(), "(removed)");
    if before.len() + after.len() <= SHORT {
        // The mock's "7.0.0 to 6.4.2" on one line.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            badge(ui, theme, before, Look::Bad);
            ui.label(RichText::new("to").size(12.0).color(p.ink_2));
            badge(ui, theme, after, Look::Ok);
        });
    } else {
        // Long values (an image reference) each get a line, so none is cut into pieces.
        badge(ui, theme, before, Look::Bad);
        ui.label(RichText::new("to").size(12.0).color(p.ink_2));
        badge(ui, theme, after, Look::Ok);
    }
    ui.add_space(4.0);
}

fn checks(ui: &mut Ui, theme: &Theme, list: &[ApplyCheck]) {
    heading(ui, theme, "Checks", 14.0);
    for check in list {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            pill(
                ui,
                &theme.palette,
                PillTone::of(tone_of(check)),
                &check.label(),
            );
            ui.add(
                Label::new(
                    RichText::new(check.explanation())
                        .size(12.0)
                        .color(theme.palette.ink_3),
                )
                .wrap(),
            );
        });
    }
}

fn tone_of(check: &ApplyCheck) -> Tone {
    check.tone()
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn heading(ui: &mut Ui, theme: &Theme, text: &str, above: f32) {
    ui.add_space(above + 6.0);
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink),
    );
    ui.add_space(2.0);
}

/// `.notice`: a soft box with an icon, an optional bold title and the words.
fn notice(ui: &mut Ui, theme: &Theme, look: Look, title: Option<&str>, text: &str) {
    let p = theme.palette;
    let (ink, soft) = look.colors(theme);
    let icon = match look {
        Look::Bad | Look::Warn => theme::icons::WARNING,
        Look::Info | Look::Ok | Look::Accent => egui_phosphor::regular::INFO,
    };
    let edge = match look {
        Look::Ok => ink,
        Look::Info | Look::Warn | Look::Bad | Look::Accent => p.line,
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(RichText::new(icon).size(18.0).color(ink));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if let Some(title) = title {
                        ui.add(
                            Label::new(
                                RichText::new(title)
                                    .font(theme::semibold_font(13.0))
                                    .color(p.ink),
                            )
                            .wrap(),
                        );
                    }
                    ui.add(Label::new(RichText::new(text).color(p.ink)).wrap());
                });
            });
        });
    ui.add_space(8.0);
}

/// `.badge`.
fn badge(ui: &mut Ui, theme: &Theme, text: &str, look: Look) {
    let (ink, soft) = look.colors(theme);
    Frame::new()
        .fill(soft)
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(7, 0))
        .show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(text)
                        .font(theme::semibold_font(11.0))
                        .color(ink),
                )
                .wrap(),
            );
        });
}

fn button(ui: &mut Ui, theme: &Theme, text: &str) -> bool {
    let p = theme.palette;
    ui.add(
        Button::new(RichText::new(text).color(p.ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, 30.0)),
    )
    .clicked()
}

/// One cell of a three column row.
enum Cell<'a> {
    Head(&'a str),
    Path(&'a str),
    Badge(&'a str, Look),
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn row(ui: &mut Ui, theme: &Theme, widths: [f32; 3], cells: [Cell<'_>; 3]) {
    let p = theme.palette;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (width, cell) in widths.into_iter().zip(cells) {
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(width - 6.0);
                match cell {
                    Cell::Head(text) => {
                        ui.label(RichText::new(text).size(11.0).color(p.ink_3));
                    }
                    Cell::Path(text) => {
                        ui.add(
                            Label::new(
                                RichText::new(text)
                                    .font(FontId::monospace(12.0))
                                    .color(p.ink),
                            )
                            .wrap(),
                        );
                    }
                    Cell::Badge(text, look) => badge(ui, theme, text, look),
                }
            });
        }
    });
    ui.add_space(4.0);
}
