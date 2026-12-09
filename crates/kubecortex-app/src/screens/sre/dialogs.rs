//! The screen's dialogs: "Why not 24" (each detector that did not run, or ran partly, on which
//! context and why, and the watched contexts with no pass yet), the triage line's Details (the
//! engine's reason), and the issue's Dismiss (with a reason) and Mute this kind here (the rule the
//! engine would add). Esc or a click outside closes them, before anything else.
//!
//! provenance: derived: `design/mock/index.html` actions `sredismiss`, `sredismissgo`, `sremute`,
//! `sremutego` (2026-12-09), worded to the engine (`IssueBook::dismiss`, `Api::sre_mute`).

use super::{Dialog, SreAction, SreView, State, issue_words, words};
use crate::shell::ClockZone;
use crate::theme::{self, Theme};
use egui::{Align2, Color32, CornerRadius, Frame, Id, Margin, Modal, RichText, Stroke, Ui, vec2};
use kubecortex_core::sre::{Issue, MuteRule};

/// Draws the open dialog, if one is, and closes it when asked.
pub(super) fn show(
    ctx: &egui::Context,
    theme: &Theme,
    state: &mut State,
    view: &SreView,
    zone: ClockZone,
) {
    let Some(dialog) = state.dialog else {
        return;
    };
    let (title, lines) = match dialog {
        Dialog::Coverage => coverage_lines(view),
        Dialog::Triage => words::triage_details(&view.triage, zone),
        Dialog::Dismiss | Dialog::Mute => {
            issue_dialog(ctx, theme, state, view, dialog);
            return;
        }
    };
    if modal(ctx, theme, &title, &lines) {
        state.dialog = None;
    }
}

fn coverage_lines(view: &SreView) -> (String, Vec<String>) {
    let Some(coverage) = &view.status.coverage else {
        return (
            "Coverage".to_owned(),
            vec!["No detection pass is recorded.".to_owned()],
        );
    };
    let (figure, _) = words::coverage(coverage);
    let mut lines: Vec<String> = coverage
        .gaps
        .iter()
        .map(|gap| {
            let how = if gap.partial {
                "ran partly"
            } else {
                "did not run"
            };
            format!(
                "{}: {} {how}: {}",
                gap.context.as_str(),
                gap.detector.label(),
                gap.reason
            )
        })
        .collect();
    lines.extend(
        coverage
            .waiting
            .iter()
            .map(|c| format!("{}: no detection pass has finished yet", c.as_str())),
    );
    (figure, lines)
}

/// Dismiss or Mute for the open issue. Confirming hands the app the action and closes the pane
/// (the mock clears the selection); Cancel, Esc or a click outside only closes the dialog.
fn issue_dialog(
    ctx: &egui::Context,
    theme: &Theme,
    state: &mut State,
    view: &SreView,
    dialog: Dialog,
) {
    let issue = state
        .pane
        .key()
        .and_then(|id| view.issues.iter().find(|i| &i.id == id));
    let Some(issue) = issue else {
        state.dialog = None;
        return;
    };
    let id = issue.id.clone();
    let mute = view.open.as_ref().filter(|e| e.id == id).map(|e| &e.mute);
    let p = theme.palette;
    let reason = &mut state.reason;
    let (close, confirmed) = frame(ctx, theme, |ui| match dialog {
        Dialog::Dismiss => {
            title(ui, theme, "Dismiss this issue?");
            wrapped(
                ui,
                p.ink_2,
                &format!(
                    "{}. It moves to Dismissed and stays there while its findings hold; if they                      clear and come back later, it opens again.",
                    issue.title
                ),
            );
            ui.label(RichText::new("Reason, optional, kept with the issue").color(p.ink_2));
            ui.add(
                egui::TextEdit::multiline(reason)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            buttons(ui, "Dismiss")
        }
        Dialog::Coverage | Dialog::Triage => (true, false),
        Dialog::Mute => mute_body(ui, theme, mute, issue),
    });
    if confirmed {
        let action = match dialog {
            Dialog::Dismiss => {
                let typed = std::mem::take(&mut state.reason);
                Some(SreAction::Dismiss(
                    id,
                    Some(typed).filter(|r| !r.trim().is_empty()),
                ))
            }
            Dialog::Mute => Some(SreAction::Mute(id)),
            Dialog::Coverage | Dialog::Triage => None,
        };
        state.actions.extend(action);
        state.pane.close();
        state.dialog = None;
    } else if close {
        state.dialog = None;
    }
}

/// The Mute dialog's facts, sentence and buttons: (cancel or close, confirm).
fn mute_body(
    ui: &mut Ui,
    theme: &Theme,
    mute: Option<&Result<MuteRule, String>>,
    issue: &Issue,
) -> (bool, bool) {
    let p = theme.palette;
    title(ui, theme, "Mute this kind here?");
    match mute {
        Some(Ok(rule)) => {
            let (detector, place) = issue_words::mute_facts(rule, issue);
            egui::Grid::new("sre-mute-facts")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Detector").size(12.0).color(p.ink_3));
                    ui.label(RichText::new(detector).color(p.ink));
                    ui.end_row();
                    ui.label(RichText::new("Where").size(12.0).color(p.ink_3));
                    ui.label(RichText::new(place).color(p.ink));
                    ui.end_row();
                });
            wrapped(
                ui,
                p.ink_2,
                "From the next detection pass, findings of this kind there are not shown as \
                 issues until you remove the rule in Settings > SRE agent > Mute rules. Other \
                 detectors still report there, including the other detectors of this issue.",
            );
            buttons(ui, "Mute")
        }
        Some(Err(why)) => {
            wrapped(ui, p.ink_2, &format!("No rule can be made: {why}."));
            (ui.button("Close").clicked(), false)
        }
        None => (ui.button("Close").clicked(), false),
    }
}

fn title(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(15.0))
            .color(theme.palette.ink),
    );
}

fn wrapped(ui: &mut Ui, color: Color32, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

/// Cancel and the confirm button: (cancel pressed, confirm pressed).
fn buttons(ui: &mut Ui, confirm: &str) -> (bool, bool) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let go = ui.button(confirm).clicked();
        let cancel = ui.button("Cancel").clicked();
        (cancel, go)
    })
    .inner
}

/// The dialogs' modal: (should close, confirmed).
fn frame(
    ctx: &egui::Context,
    theme: &Theme,
    body: impl FnOnce(&mut Ui) -> (bool, bool),
) -> (bool, bool) {
    let id = Id::new("sre-dialog");
    let p = theme.palette;
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 120.0));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal)
        .inner_margin(Margin::symmetric(20, 16));
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui: &mut Ui| {
            ui.set_width(480.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui)
        });
    let (close, confirmed) = response.inner;
    (response.should_close() || close, confirmed)
}

/// A small modal with a title, lines and Close. True when it should close.
fn modal(ctx: &egui::Context, theme: &Theme, title: &str, lines: &[String]) -> bool {
    let id = Id::new("sre-dialog");
    let p = theme.palette;
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 120.0));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal)
        .inner_margin(Margin::symmetric(20, 16));
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui: &mut Ui| {
            ui.set_width(480.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font(15.0))
                    .color(p.ink),
            );
            for line in lines {
                ui.add(egui::Label::new(RichText::new(line).color(p.ink_2)).wrap());
            }
            ui.add_space(6.0);
            ui.button("Close").clicked()
        });
    response.should_close() || response.inner
}
