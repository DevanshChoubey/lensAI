//! The notices of the Problems screen: what the list may be missing, and the all-clear.

use crate::screens::states::{self, Tone};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// The banner above a list that is partial (rule A1): which inputs could not be read, so the
/// problems in them are not shown. Whatever the engine left out is named here, in its words.
pub(super) fn incomplete(ui: &mut Ui, theme: &Theme, missing: &[String]) {
    let p = &theme.palette;
    let list = if missing.is_empty() {
        "the backend did not say which parts are missing.".to_owned()
    } else {
        missing.join("; ")
    };
    let mut text = egui::text::LayoutJob::default();
    text.append(
        "Problems may be incomplete:",
        0.0,
        egui::TextFormat::simple(theme::semibold_font(13.0), p.ink),
    );
    text.append(
        &format!(" {list}"),
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(13.0), p.ink),
    );
    Frame::new()
        .fill(p.warn_soft)
        .stroke(Stroke::new(1.0, p.warn.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(
                    RichText::new(theme::icons::WARNING)
                        .size(18.0)
                        .color(p.warn),
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(text);
                    ui.label(
                        RichText::new(
                            "A problem in what could not be read is not listed here. That is not the same as none.",
                        )
                        .color(p.ink),
                    );
                });
            });
        });
    ui.add_space(14.0);
}

/// Nothing failing or stuck, and nothing missing. `live` says whether the watches behind it are
/// still connected.
pub(super) fn all_clear(ui: &mut Ui, theme: &Theme, live: bool) {
    let basis = if live {
        "The watches are connected and nothing in them is failing or stuck."
    } else {
        "The last state seen had nothing failing or stuck. The watches are not connected now."
    };
    states::card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::SHIELD_CHECK,
        "No problems in this cluster",
        &[basis.to_owned()],
    );
}

/// An empty list that is also partial: what could be read had none, which says nothing about the
/// rest (rule A1). Never the all-clear.
pub(super) fn none_found_but_incomplete(ui: &mut Ui, theme: &Theme) {
    states::card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::WARNING,
        "No problems found in what could be read",
        &["The parts listed above could not be read, so this is not an all-clear.".to_owned()],
    );
}
