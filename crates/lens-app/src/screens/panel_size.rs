//! The width of a right-hand panel that the user can resize (the Assistant panel): a handle on
//! its inner edge, at least [`side_pane::MIN_WIDTH`] and at most [`side_pane::MAX_SHARE`] of the
//! room, kept for the session in the egui context under the panel's `key`, as the object side
//! pane keeps its own (`design/mock/NOTES.md`, "Resizable panels, 80% limit").
//!
//! Owner request 2026-11-30: panels "always expandable ... stretchable to 80 percent".

use super::side_pane::{MAX_SHARE, clamp_width};
use crate::theme::Theme;
use egui::{Id, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType};

/// Width of the grab area over the panel's edge.
const GRIP: f32 = 7.0;

fn width_id(key: &str) -> Id {
    Id::new(("lens-panel-width", key))
}

fn wide_id(key: &str) -> Id {
    Id::new(("lens-panel-expanded", key))
}

/// Whether the panel `key` is expanded to the most it may take.
pub(crate) fn is_expanded(ctx: &egui::Context, key: &str) -> bool {
    ctx.data(|d| d.get_temp::<bool>(wide_id(key)))
        .unwrap_or(false)
}

/// Expands the panel `key` to the most it may take, or goes back to the width it was set to.
pub(crate) fn set_expanded(ctx: &egui::Context, key: &str, on: bool) {
    ctx.data_mut(|d| d.insert_temp(wide_id(key), on));
}

/// The width the panel `key` is drawn at in `room` points: the widest it may be when expanded,
/// else the dragged width or `default`, kept inside the limits.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn width(ctx: &egui::Context, key: &str, default: f32, room: f32) -> f32 {
    if is_expanded(ctx, key) {
        return clamp_width(room * MAX_SHARE, room);
    }
    let stored = ctx.data(|d| d.get_temp::<f32>(width_id(key)));
    clamp_width(stored.unwrap_or(default), room)
}

/// The handle over the left edge of `panel`, in a `room` wide area whose right edge the panel
/// touches. Dragging sets the width (and ends an expansion). Draw it after the panel's content so
/// it wins the hit test.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn handle(ui: &mut Ui, theme: &Theme, key: &str, panel: Rect, room: f32) {
    let strip = Rect::from_x_y_ranges(
        (panel.left() - GRIP / 2.0)..=(panel.left() + GRIP / 2.0),
        panel.y_range(),
    );
    let response = ui
        .interact(strip, ui.id().with(("panel-grip", key)), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Resize the panel"));
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let wanted = panel.right() - pointer.x;
        ui.ctx().data_mut(|d| {
            d.insert_temp(width_id(key), clamp_width(wanted, room));
            d.insert_temp(wide_id(key), false);
        });
        ui.ctx().request_repaint();
    }
    if response.hovered() || response.dragged() {
        ui.painter().vline(
            panel.left(),
            panel.y_range(),
            Stroke::new(3.0, theme.palette.accent),
        );
    }
}

#[cfg(test)]
mod tests;
