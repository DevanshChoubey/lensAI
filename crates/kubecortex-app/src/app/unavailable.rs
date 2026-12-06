//! The window shown when the app cannot start.

use super::current_theme;
use crate::{shell::window_frame, theme};
use egui::{RichText, Ui};

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn unavailable_window(ui: &mut Ui, message: &str) {
    let theme = current_theme(ui);
    window_frame::title_strip(ui, &theme);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme.palette.sheet))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.label(
                    RichText::new("KubeCortex AI cannot reach a cluster backend")
                        .font(theme::semibold_font(20.0))
                        .color(theme.palette.ink),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(message).color(theme.palette.ink_2));
            });
        });
}
