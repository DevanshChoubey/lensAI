//! The sidebar's navigation rows, in the full and the icon layout (Wave 19: U9, U21), and the
//! Collapse button at the foot of the list.
//!
//! A row's count is a neutral total and a red count of what is bad, both worked out by the engine
//! (rule C5) and handed in as a [`NavCount`]; this file only draws them and says what they count.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use super::chrome::NavCount;
use super::sidebar::NavItem;
use crate::menu::{self, ScreenPress};
use crate::theme::{self, Palette};
use egui::{
    Align2, FontId, Painter, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
    pos2,
};

/// Width of the sidebar panel in the icon layout (the mock's `52px` column).
pub(super) const ICON_PANEL_WIDTH: f32 = 52.0;
/// Width of the sidebar panel in the full layout.
pub(super) const FULL_PANEL_WIDTH: f32 = 232.0;
/// The height of a nav row (`.nav a`, 28.8 px).
const ROW_HEIGHT: f32 = 28.8;

/// What a row shows beside its name.
#[derive(Debug, Clone, Copy)]
pub(super) struct RowCount<'a> {
    /// The entry's count, if the engine gave one.
    pub count: Option<&'a NavCount>,
    /// The count is not read yet: a shimmer pill, never a 0 (Wave 18).
    pub reading: bool,
}

/// One nav row, with its menu (Y6): how it was asked to open. `compact` is the icon layout.
pub(super) fn nav_row(
    ui: &mut Ui,
    p: &Palette,
    (item, current): (NavItem, bool),
    shown: RowCount<'_>,
    compact: bool,
) -> Option<ScreenPress> {
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // While the count is not read, the pill is a shimmer bar, never a 0 (Wave 18); the name says so.
    let name = if shown.reading && !compact {
        format!("{}, count not read yet", item.title())
    } else {
        item.title().to_owned()
    };
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, current, &name));
    let mut count_rect = None;
    if ui.is_rect_visible(rect) {
        paint_row(ui.painter(), p, rect, item, current, response.hovered());
        if compact {
            if let Some(count) = shown.count {
                paint_icon_badge(ui.painter(), p, rect, count);
            }
        } else {
            if let Some(count) = shown.count {
                count_rect = paint_counts(ui.painter(), p, rect, count);
            }
            if shown.reading {
                crate::skeleton::bar_in(ui, reading_pill(rect));
            }
        }
    }
    if let (Some(at), Some(count)) = (count_rect, shown.count) {
        let words = count.words();
        let tip = ui.interact(at, response.id.with("count"), Sense::hover());
        tip.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &words));
        tip.on_hover_text(&words);
    }
    if compact {
        let tip = shown.count.map_or_else(
            || item.title().to_owned(),
            |c| format!("{}: {}", item.title(), c.words()),
        );
        response.clone().on_hover_text(tip);
    }
    menu::screen(&response, item)
}

/// The row's background, icon and (in the full layout) name.
fn paint_row(painter: &Painter, p: &Palette, rect: Rect, item: NavItem, current: bool, hot: bool) {
    let compact = rect.width() < 100.0;
    if current {
        painter.rect_filled(rect, 8, p.sheet);
        painter.rect_stroke(rect, 8, Stroke::new(1.0, p.line), StrokeKind::Inside);
    } else if hot {
        painter.rect_filled(rect, 8, p.sheet_3);
    }
    let icon_color = if current { p.accent } else { p.ink_3 };
    let icon_at = if compact {
        (rect.center(), Align2::CENTER_CENTER)
    } else {
        (
            rect.left_center() + Vec2::new(10.0, 0.0),
            Align2::LEFT_CENTER,
        )
    };
    painter.text(
        icon_at.0,
        icon_at.1,
        item.icon(),
        FontId::proportional(16.0),
        icon_color,
    );
    if compact {
        return;
    }
    let text_color = if current || hot { p.ink } else { p.ink_2 };
    let font = if current {
        theme::semibold_font(13.0)
    } else {
        FontId::proportional(13.0)
    };
    painter.text(
        rect.left_center() + Vec2::new(35.0, 0.0),
        Align2::LEFT_CENTER,
        item.title(),
        font,
        text_color,
    );
}

/// Where the shimmer pill of an unread count goes: the count's place at the row's right edge.
fn reading_pill(rect: Rect) -> Rect {
    Rect::from_min_size(
        pos2(rect.right() - 10.0 - 24.0, rect.center().y - 9.0),
        Vec2::new(24.0, 18.0),
    )
}

/// `.nav a .count.c19`: the neutral total, then an amber dot when the entry has a warning (the SRE
/// agent paused, Wave 34), then a red dot and the red count of what is bad. Returns the rectangle
/// the figures take, for their tooltip. A total of 0 is drawn (an empty list is 0); a bad count of
/// 0 draws nothing.
fn paint_counts(painter: &Painter, p: &Palette, rect: Rect, count: &NavCount) -> Option<Rect> {
    let mut right = rect.right() - 10.0;
    let mut left = right;
    if count.bad > 0 {
        let galley =
            painter.layout_no_wrap(count.bad.to_string(), theme::semibold_font(11.5), p.bad);
        let width = galley.size().x;
        let at = pos2(right - width, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, p.bad);
        painter.circle_filled(pos2(at.x - 3.0 - 3.0, rect.center().y), 3.0, p.bad);
        left = at.x - 9.0;
        right = left - 7.0;
    }
    if count.warn.is_some() {
        painter.circle_filled(pos2(right - 3.0, rect.center().y), 3.5, p.warn);
        left = right - 7.0;
        right = left - 7.0;
    }
    if let Some(total) = count.total {
        let galley = painter.layout_no_wrap(total.to_string(), FontId::proportional(12.0), p.ink_3);
        let at = pos2(
            right - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(at, galley, p.ink_3);
        left = at.x;
    }
    (left < rect.right() - 10.0).then(|| {
        Rect::from_min_max(
            pos2(left - 2.0, rect.top()),
            pos2(rect.right() - 8.0, rect.bottom()),
        )
    })
}

/// The icon layout's badge: a small pill at the icon's top right (`.c19b` in `w19-sbi`) with the
/// red count, amber when the entry has a warning (the mock's rail item: the count, or "!" alone).
/// The neutral total is not drawn there.
fn paint_icon_badge(painter: &Painter, p: &Palette, rect: Rect, count: &NavCount) {
    let text = match (count.bad, &count.warn) {
        (0, None) => return,
        (0, Some(_)) => "!".to_owned(),
        (n, _) => n.to_string(),
    };
    let (ink, soft) = if count.warn.is_some() {
        (p.warn, p.warn_soft)
    } else {
        (p.bad, p.bad_soft)
    };
    let galley = painter.layout_no_wrap(text, theme::semibold_font(10.0), ink);
    let size = Vec2::new((galley.size().x + 8.0).max(14.0), 14.0);
    let pill = Rect::from_min_size(pos2(rect.right() - size.x, rect.top() + 1.0), size);
    painter.rect_filled(pill, 7, soft);
    painter.galley(
        pos2(
            pill.center().x - galley.size().x / 2.0,
            pill.center().y - galley.size().y / 2.0,
        ),
        galley,
        ink,
    );
}

/// The Collapse (or Expand) button after the last group, with its `Ctrl B` key cap in the full
/// layout. True when clicked.
pub(super) fn collapse_button(ui: &mut Ui, p: &Palette, compact: bool) -> bool {
    ui.add_space(14.0);
    let (label, tip, icon) = if compact {
        (
            "Sidebar: show labels",
            "Show the sidebar labels (Ctrl+B)",
            egui_phosphor::regular::SIDEBAR,
        )
    } else {
        (
            "Sidebar: icons only",
            "Collapse the sidebar to icons (Ctrl+B)",
            egui_phosphor::regular::SIDEBAR_SIMPLE,
        )
    };
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let ink = if response.hovered() { p.ink } else { p.ink_3 };
        if response.hovered() {
            painter.rect_filled(rect, 8, p.sheet_3);
        }
        if compact {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                icon,
                FontId::proportional(16.0),
                ink,
            );
        } else {
            painter.text(
                rect.left_center() + Vec2::new(10.0, 0.0),
                Align2::LEFT_CENTER,
                format!("{icon}  Collapse"),
                FontId::proportional(12.0),
                ink,
            );
            crate::keymap::view::paint_kbd_trailing(ui, p, rect, "Ctrl B");
        }
    }
    response.clone().on_hover_text(tip);
    response.clicked()
}

/// The neutral group divider of the icon layout (a hairline where the group header was).
pub(super) fn icon_divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 21.0), Sense::hover());
    ui.painter().hline(
        rect.x_range().shrink(6.0),
        rect.center().y,
        Stroke::new(1.0, p.line),
    );
}
