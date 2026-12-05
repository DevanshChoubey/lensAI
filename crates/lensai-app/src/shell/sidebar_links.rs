//! What Wave 28 moved from the cluster rail into the sidebar (block "Wave 28 (2026-12-06)" in
//! `design/mock/index.html`): the slim row pinned to the sidebar's bottom with Settings and Theme
//! (`.nav-foot`). The Home and SRE twin links wait for their screens (PR 56 review, 2026-12-06):
//! neither is drawn until the app has the screen.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use crate::theme::{Palette, Theme, icons};
use egui::{Align2, FontId, Response, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

/// The foot's buttons (`.nav-foot button{height:30px;min-width:30px}`).
const FOOT_BUTTON_H: f32 = 30.0;
/// The space above the foot's buttons and the space below them (`padding:8px 0 10px`).
const FOOT_TOP: f32 = 8.0;
const FOOT_BOTTOM: f32 = 10.0;
/// The space between the list and the foot's top line (`margin-top:10px`).
const FOOT_GAP: f32 = 10.0;

/// What a click in the foot asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FootAction {
    /// Settings was clicked.
    Settings,
    /// Theme was clicked.
    Theme,
}

/// The height the foot takes at the bottom of the sidebar, in the full or the icon layout (where
/// its two buttons are stacked).
pub(super) fn foot_height(compact: bool) -> f32 {
    let buttons = if compact {
        2.0 * FOOT_BUTTON_H + 2.0
    } else {
        FOOT_BUTTON_H
    };
    FOOT_GAP + 1.0 + FOOT_TOP + buttons + FOOT_BOTTOM
}

/// The slim row pinned to the sidebar's bottom (`.nav-foot`): a hairline, then Settings (gear and
/// label) at the left and Theme (icon alone) at the right. In the icon layout the two icons are
/// stacked. Draw it last, in the [`foot_height`] the list left free.
pub(super) fn foot(ui: &mut Ui, theme: &Theme, compact: bool) -> Option<FootAction> {
    let p = &theme.palette;
    ui.add_space(FOOT_GAP);
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(line.x_range(), line.center().y, Stroke::new(1.0, p.line));
    ui.add_space(FOOT_TOP);
    let settings = ("Settings", "Settings (Ctrl+,)", icons::GEAR);
    let theme_button = ("Theme", "Theme (Ctrl+Shift+L)", icons::CIRCLE_HALF);
    let mut action = None;
    if compact {
        let width = ui.available_width();
        if foot_button(ui, p, settings, Vec2::new(width, FOOT_BUTTON_H), false).clicked() {
            action = Some(FootAction::Settings);
        }
        ui.add_space(2.0);
        if foot_button(ui, p, theme_button, Vec2::new(width, FOOT_BUTTON_H), false).clicked() {
            action = Some(FootAction::Theme);
        }
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let width = settings_width(ui, settings.0);
            if foot_button(ui, p, settings, Vec2::new(width, FOOT_BUTTON_H), true).clicked() {
                action = Some(FootAction::Settings);
            }
            let rest = ui.available_width() - FOOT_BUTTON_H;
            ui.add_space(rest.max(0.0));
            if foot_button(ui, p, theme_button, Vec2::splat(FOOT_BUTTON_H), false).clicked() {
                action = Some(FootAction::Theme);
            }
        });
    }
    ui.add_space(FOOT_BOTTOM);
    action
}

/// Settings' width: 8 px padding, the 16 px gear, a 6 px gap, the label, 8 px padding
/// (`padding:0 8px;gap:6px`).
fn settings_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(12.5),
        egui::Color32::PLACEHOLDER,
    );
    8.0 + 16.0 + 6.0 + galley.size().x + 8.0
}

/// One button of the foot: the icon, with its label when `labelled`; the name and tooltip always.
fn foot_button(
    ui: &mut Ui,
    p: &Palette,
    (label, tip, icon): (&str, &str, &str),
    size: Vec2,
    labelled: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hot = response.hovered();
        if hot {
            painter.rect_filled(rect, 8, p.sheet_3);
        }
        let ink = if hot { p.ink } else { p.ink_2 };
        if labelled {
            let icon_at = rect.left_center() + Vec2::new(8.0 + 8.0, 0.0);
            painter.text(
                icon_at,
                Align2::CENTER_CENTER,
                icon,
                FontId::proportional(16.0),
                ink,
            );
            painter.text(
                rect.left_center() + Vec2::new(8.0 + 16.0 + 6.0, 0.0),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(12.5),
                ink,
            );
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                icon,
                FontId::proportional(16.0),
                ink,
            );
        }
    }
    response.on_hover_text(tip)
}
