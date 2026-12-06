//! The Reasons panel (`.panel` with "Reasons" in the mock): each reason with how often it
//! happened. The counts are the engine's (`Api::event_reasons`, rule C5); this draws them.

use crate::screens::states::{self, Body};
use crate::theme::{self, Theme};
use egui::{Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::EventReasonCount;

/// Width of the panel (`grid-template-columns:200px`).
pub(super) const WIDTH: f32 = 200.0;

/// What is left of it inside the frame's 16 point margin and 1 point border on both sides.
const INNER_WIDTH: f32 = 166.0;

/// Draws the panel for the engine's answer (`None` before it has one).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    counts: Option<&kubecortex_core::QueryResult<Vec<EventReasonCount>>>,
    warnings_only: bool,
    filtered: bool,
) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(egui::CornerRadius::same(theme.radii.xl))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(INNER_WIDTH);
            ui.vertical(|ui| body(ui, theme, counts, warnings_only, filtered));
        });
}

fn body(
    ui: &mut Ui,
    theme: &Theme,
    counts: Option<&kubecortex_core::QueryResult<Vec<EventReasonCount>>>,
    warnings_only: bool,
    filtered: bool,
) {
    let p = &theme.palette;
    ui.label(
        RichText::new("Reasons")
            .font(theme::semibold_font(14.0))
            .color(p.ink),
    );
    ui.add_space(6.0);
    match states::classify(counts) {
        Body::Rows { rows, .. } => list(ui, theme, rows, warnings_only),
        Body::Connecting => note(ui, theme, "Waiting for the first answer."),
        Body::Unsupported(reason) => note(ui, theme, reason),
        Body::Forbidden(error) | Body::Failed(error) => note(ui, theme, &error.message),
    }
    if filtered {
        ui.add_space(8.0);
        note(ui, theme, "Counts cover every event, not the filter.");
    }
}

fn note(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme.palette.ink_3)).wrap());
}

fn list(ui: &mut Ui, theme: &Theme, rows: &[EventReasonCount], warnings_only: bool) {
    let p = &theme.palette;
    if rows.is_empty() {
        let what = if warnings_only { "warning " } else { "" };
        note(ui, theme, &format!("No {what}events to count."));
        return;
    }
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.spacing_mut().interact_size.y = 16.0;
    for row in rows {
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(RichText::new(&row.reason).color(p.ink))
                    .selectable(false)
                    .truncate(),
            )
            .on_hover_text(format!(
                "{} event objects, {} occurrences",
                row.events, row.occurrences
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(row.occurrences.to_string()).color(p.ink_3));
            });
        });
    }
}
