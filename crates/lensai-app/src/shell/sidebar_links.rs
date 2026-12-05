//! What Wave 28 moved from the cluster rail into the sidebar (block "Wave 28 (2026-12-06)" in
//! `design/mock/index.html`): the Home and SRE twin links under "Go to", and the slim row pinned
//! to the sidebar's bottom with Settings and Theme (`.nav-foot`).
//!
//! The twin's count is the engine's ([`TwinCount`], from `Api::twin_status`); the sidebar never
//! counts incidents itself (rule C5). Neither Home nor the twin is a screen of the app yet, so
//! both links are drawn off with the "Not built yet" tooltip, as the rail drew Home.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use super::chrome::TwinCount;
use super::sidebar::NOT_BUILT;
use crate::theme::{self, Palette, Theme, icons};
use egui::{Align2, FontId, Rect, Response, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2};

/// The height of a link row: the nav rows' (`.nav a`, 28.8 px).
const ROW_HEIGHT: f32 = 28.8;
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

/// "Home, across clusters" and "SRE twin", right under "Go to" (the mock inserts them after
/// `.nav-find`). Icons alone in the icon layout.
pub(super) fn go_links(ui: &mut Ui, p: &Palette, compact: bool, twin: Option<&TwinCount>) {
    link(
        ui,
        p,
        (icons::HOUSE, "Home, across clusters"),
        compact,
        None,
    );
    link(
        ui,
        p,
        (egui_phosphor::regular::HEARTBEAT, "SRE twin"),
        compact,
        twin,
    );
}

/// One link row, drawn off (no screen behind it yet), with the twin's count when given.
fn link(
    ui: &mut Ui,
    p: &Palette,
    (icon, label): (&str, &str),
    compact: bool,
    count: Option<&TwinCount>,
) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, false, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let (at, align) = if compact {
            (rect.center(), Align2::CENTER_CENTER)
        } else {
            (
                rect.left_center() + Vec2::new(10.0, 0.0),
                Align2::LEFT_CENTER,
            )
        };
        let dim = 0.5;
        painter.text(
            at,
            align,
            icon,
            FontId::proportional(16.0),
            p.ink_3.gamma_multiply(dim),
        );
        if !compact {
            painter.text(
                rect.left_center() + Vec2::new(35.0, 0.0),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(13.0),
                p.ink_2.gamma_multiply(dim),
            );
        }
    }
    if let Some(count) = count {
        count_figure(ui, p, rect, count, compact);
    }
    response.on_hover_text(format!("{label}: {NOT_BUILT}"));
}

/// The twin's open incidents at the row's right edge, as the mock's Wave 19 counts draw a figure
/// with no red count of its own (`w19Nav`, `.count.c19`): the total in grey, then, when one is
/// high severity and the twin runs, a red dot and a red "!" (`.c19b`). In the icon layout only
/// the red mark is drawn, at the icon's corner. Its name and tooltip say what it counts.
fn count_figure(ui: &Ui, p: &Palette, row: Rect, count: &TwinCount, compact: bool) {
    let painter = ui.painter();
    let mut right = row.right() - 10.0;
    let mut area: Option<Rect> = None;
    if count.is_bad() {
        let galley = painter.layout_no_wrap("!".to_owned(), theme::semibold_font(11.5), p.bad);
        let size = galley.size();
        let at = if compact {
            pos2(row.right() - size.x - 2.0, row.top() + 1.0)
        } else {
            pos2(right - size.x, row.center().y - size.y / 2.0)
        };
        painter.galley(at, galley, p.bad);
        let dot = pos2(at.x - 6.0, at.y + size.y / 2.0);
        painter.circle_filled(dot, 3.0, p.bad);
        area = Some(Rect::from_min_max(pos2(dot.x - 3.0, at.y), at + size));
        right = dot.x - 3.0 - 7.0;
    }
    if !compact {
        let total = count.open.total.to_string();
        let galley = painter.layout_no_wrap(total, FontId::proportional(12.0), p.ink_3);
        let size = galley.size();
        let at = pos2(right - size.x, row.center().y - size.y / 2.0);
        painter.galley(at, galley, p.ink_3);
        let figure = Rect::from_min_size(at, size);
        area = Some(area.map_or(figure, |a| a.union(figure)));
    }
    let Some(area) = area else {
        return;
    };
    let words = count.words();
    let id = ui.id().with("sre-twin-count");
    let tip = ui.interact(area.expand(2.0).intersect(row), id, Sense::hover());
    tip.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &words));
    tip.on_hover_text(&words);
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
