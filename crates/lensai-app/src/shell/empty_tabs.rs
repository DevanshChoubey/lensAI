//! The sheet with no tab open (UXR-T1, the mock's `SCREENS.notabs`): "No open tabs", the four
//! most recently closed tabs to reopen, Go to and Reopen closed tab.

use super::sidebar::NavItem;
use super::tabs::TabAction;
use crate::keymap::view::kbd;
use crate::theme::{self, Theme};
use egui::{Align, Layout, RichText, Ui, WidgetInfo, WidgetType};
use egui_phosphor::regular::{ARROW_COUNTER_CLOCKWISE, BROWSERS, MAGNIFYING_GLASS};

/// How many closed tabs get a button (`S.closedTabs.slice(-4)`).
const SHOWN: usize = 4;

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
/// Draws the empty sheet. `closed` is the closed-tab stack, the most recent last.
pub(super) fn show(ui: &mut Ui, theme: &Theme, closed: &[NavItem]) -> Vec<TabAction> {
    let p = &theme.palette;
    let mut actions = Vec::new();
    let height = ui.available_height();
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        Layout::top_down(Align::Center),
        |ui| {
            ui.add_space((height / 2.0 - 90.0).max(16.0));
            ui.label(RichText::new(BROWSERS).size(16.0).color(p.ink_3));
            ui.add_space(8.0);
            ui.label(
                RichText::new("No open tabs")
                    .font(theme::semibold_font(14.0))
                    .color(p.ink),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Pick a screen in the sidebar, or press Ctrl+K to go anywhere.")
                    .size(13.0)
                    .color(p.ink_3),
            );
            ui.add_space(12.0);
            let recent: Vec<NavItem> = closed.iter().rev().take(SHOWN).copied().collect();
            if !recent.is_empty() {
                centred_row(ui, recent.len(), |ui| {
                    for item in &recent {
                        let words = format!("{ARROW_COUNTER_CLOCKWISE}  {}", item.title());
                        let button = ui.button(words);
                        let label = format!("Reopen {}", item.title());
                        button
                            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
                        if button.clicked() {
                            actions.push(TabAction::Reopen(Some(*item)));
                        }
                    }
                });
                ui.add_space(6.0);
            }
            centred_row(ui, 2, |ui| {
                let go = keyed_button(
                    ui,
                    theme,
                    &format!("{MAGNIFYING_GLASS}  Go to"),
                    "Ctrl K",
                    true,
                );
                if go.clicked() {
                    actions.push(TabAction::OpenPalette);
                }
                let can = !closed.is_empty();
                let again = keyed_button(ui, theme, "Reopen closed tab", "Ctrl Shift T", can);
                if again.clicked() {
                    actions.push(TabAction::Reopen(None));
                }
            });
        },
    );
    actions
}

/// A row of buttons, centred in the sheet.
fn centred_row(ui: &mut Ui, _count: usize, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), add);
    });
}

/// A button with its words and a key cap, named "words keys" (as the mock's `<kbd>` reads).
fn keyed_button(
    ui: &mut Ui,
    theme: &Theme,
    words: &str,
    keys: &str,
    enabled: bool,
) -> egui::Response {
    let p = theme.palette;
    let inner = ui.add_enabled_ui(enabled, |ui| {
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, p.line_2))
            .corner_radius(egui::CornerRadius::same(theme.radii.m))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let ink = if enabled { p.ink } else { p.ink_3 };
                    ui.label(RichText::new(words).size(13.0).color(ink));
                    kbd(ui, &p, keys);
                });
            })
            .response
    });
    let plain = words
        .trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
        .trim();
    let response = ui.interact(
        inner.inner.rect,
        egui::Id::new(("empty-tabs", keys)),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let name = format!("{plain} {keys}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &name));
    response
}
