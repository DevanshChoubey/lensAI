//! The column widths of the Pods list: the edge of a header is dragged, a double click puts the
//! column back, and the widths are remembered (Wave 24, approved 2026-12-05).

use super::super::table::{self, Column};
use super::CHECK;
use crate::theme::Theme;
use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};
use kubecortex_core::PODS_COLUMN_WIDTHS;
use std::collections::BTreeMap;

/// How wide the strip over a column's edge is that takes the drag.
const GRIP: f32 = 8.0;

/// The widths the user gave columns, by name in the settings.
#[derive(Debug, Clone, Default)]
pub(in crate::screens) struct Widths {
    /// What is in force.
    pub(super) given: BTreeMap<String, u16>,
    /// Whether they changed since the app last saved them.
    changed: bool,
    /// Whether the settings were read: from then on a width holds even where it cannot be saved.
    read: bool,
}

/// The name of a column in the settings.
fn name(column: &Column) -> String {
    column.title.to_lowercase()
}

impl Widths {
    /// What the settings hold, taken once.
    pub(in crate::screens) fn set(&mut self, given: BTreeMap<String, u16>) {
        if !std::mem::replace(&mut self.read, true) {
            self.given = given;
        }
    }

    /// The widths to save, once after a change.
    pub(in crate::screens) fn take(&mut self) -> Option<BTreeMap<String, u16>> {
        std::mem::take(&mut self.changed).then(|| self.given.clone())
    }

    /// Puts them on `columns`.
    pub(super) fn apply(&self, columns: &mut [Column]) {
        for column in columns {
            if let Some(width) = self.given.get(&name(column)) {
                column.width = Some(f32::from(*width));
            }
        }
    }

    /// The strips over the header's column edges, drawn after the table.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn grips(&mut self, ui: &mut Ui, theme: &Theme, header: Rect, columns: &[Column]) {
        let shown = table::visible_columns(columns, header.width());
        let widths = table::widths(columns, &shown, header.width());
        let mut x = header.left();
        for (index, width) in shown.iter().zip(widths) {
            x += width;
            let Some(column) = columns.get(*index).filter(|_| *index != CHECK) else {
                continue;
            };
            let strip =
                Rect::from_center_size(pos2(x, header.center().y), vec2(GRIP, header.height()));
            let key = name(column);
            let id = Id::new(("pods-column-edge", *index));
            let grip = ui.interact(strip, id, Sense::click_and_drag());
            let label = format!("Resize {}", column.title);
            grip.widget_info(|| WidgetInfo::labeled(WidgetType::ResizeHandle, true, &label));
            if grip.double_clicked() {
                self.changed |= self.given.remove(&key).is_some();
                continue;
            }
            if grip.drag_started() {
                ui.data_mut(|d| d.insert_temp(id, width));
            }
            if grip.dragged() || grip.drag_stopped() {
                let start = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(width);
                let moved = grip.total_drag_delta().unwrap_or_default().x;
                if moved != 0.0 {
                    self.given.insert(key.clone(), whole(start + moved));
                }
                self.changed |= grip.drag_stopped();
            }
            if grip.hovered() || grip.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let line = Stroke::new(2.0, theme.palette.accent);
                ui.painter().vline(x, header.y_range(), line);
            }
            if grip.dragged() {
                let now = self.given.get(&key).copied().unwrap_or(whole(width));
                grip.show_tooltip_text(format!("{now} px"));
            }
        }
    }
}

/// `points` as a width the settings take.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the range first (rule A8: layout only)"
)]
fn whole(points: f32) -> u16 {
    let (least, most) = (*PODS_COLUMN_WIDTHS.start(), *PODS_COLUMN_WIDTHS.end());
    points.round().clamp(f32::from(least), f32::from(most)) as u16
}
