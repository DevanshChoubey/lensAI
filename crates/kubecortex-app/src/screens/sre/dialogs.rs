//! The list's two small dialogs: "Why not 24" (each detector that did not run, or ran partly, on
//! which context and why, and the watched contexts with no pass yet) and the triage line's
//! Details (the engine's reason). Esc or a click outside closes them, before anything else.

use super::{Dialog, SreView, State, words};
use crate::shell::ClockZone;
use crate::theme::{self, Theme};
use egui::{Align2, Color32, CornerRadius, Frame, Id, Margin, Modal, RichText, Stroke, Ui, vec2};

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
