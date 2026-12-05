//! The page furniture of the Overview: the card grid (`.grid`), the panel (`.panel`), the stat
//! card (`.stat`) and the rows of the tables inside a panel. Nothing here knows about clusters.

use crate::shell::NavItem;
use crate::theme::{self, Palette, Theme};
use egui::{
    Align, CornerRadius, Frame, Id, Layout, Margin, Rect, Response, RichText, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

/// The gap between the panels (`.grid{gap:14px}`).
pub(super) const GAP: f32 = 14.0;
/// A panel's padding (`.panel{padding:16px}`).
const PANEL_PAD: i8 = 16;

/// The width below which the page narrows (`@container ov19 (max-width:880px)`): tiles go two by
/// two and the panels stack.
pub(super) const NARROW: f32 = 880.0;
/// The gap between the four tiles (`.ov19 .grid.g4{gap:10px}`).
pub(super) const TILE_GAP: f32 = 10.0;

/// Lays `cells` out in rows of `weights.len()` columns whose widths follow `weights` (the mock's
/// `fr` units), `gap` apart, and calls `draw` for each with its width and the row's height so far.
/// Cells of one row are as tall as the tallest: the height is measured one frame and applied the
/// next, so a row settles after one repaint.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn grid(
    ui: &mut Ui,
    id: &str,
    (gap, weights): (f32, &[f32]),
    cells: usize,
    mut draw: impl FnMut(&mut Ui, usize, f32, f32),
) {
    let width = ui.available_width();
    let columns = weights.len().max(1);
    let total: f32 = weights.iter().sum::<f32>().max(f32::EPSILON);
    let span = f32::from(u8::try_from(columns).unwrap_or(u8::MAX));
    let room = (width - gap * (span - 1.0)).max(0.0);
    let mut index = 0;
    let mut row = 0_u8;
    while index < cells {
        let key = Id::new((id, row));
        let known = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
        let top = ui.cursor().min;
        let mut tallest = 0.0_f32;
        let mut x = 0.0_f32;
        for column in 0..columns {
            if index >= cells {
                break;
            }
            let each = room * weights.get(column).copied().unwrap_or(1.0) / total;
            let rect = Rect::from_min_size(pos2(top.x + x, top.y), vec2(each, 0.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(
                rect.min,
                pos2(rect.max.x, f32::INFINITY),
            )));
            draw(&mut child, index, each, known);
            tallest = tallest.max(child.min_rect().height());
            x += each + gap;
            index += 1;
        }
        ui.data_mut(|d| d.insert_temp(key, tallest));
        if (tallest - known).abs() > 0.5 {
            ui.ctx().request_repaint();
        }
        ui.allocate_rect(
            Rect::from_min_size(top, vec2(width, tallest)),
            Sense::hover(),
        );
        ui.add_space(gap);
        row = row.saturating_add(1);
    }
}

/// The column weights of the four tiles and of the panels for a page `width` wide: four tiles in
/// a row and Needs attention (two thirds) beside Capacity, or tiles two by two and panels stacked
/// under [`NARROW`] (U8).
pub(super) fn weights(width: f32) -> (&'static [f32], &'static [f32]) {
    if width < NARROW {
        (&[1.0, 1.0], &[1.0])
    } else {
        (&[1.0, 1.0, 1.0, 1.0], &[2.0, 1.0])
    }
}

/// The raised sheet of a card (`.panel`), `width` wide and at least `min_height` tall.
pub(super) fn sheet(
    ui: &mut Ui,
    theme: &Theme,
    width: f32,
    min_height: f32,
    body: impl FnOnce(&mut Ui),
) {
    sheet_padded(ui, theme, (width, min_height), (PANEL_PAD, PANEL_PAD), body);
}

/// A sheet with its own padding `(x, y)`: the short tiles use 14 and 11 (`.ov19 .panel.stat`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn sheet_padded(
    ui: &mut Ui,
    theme: &Theme,
    (width, min_height): (f32, f32),
    (pad_x, pad_y): (i8, i8),
    body: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    let (px, py) = (f32::from(pad_x), f32::from(pad_y));
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .inner_margin(Margin::symmetric(pad_x, pad_y))
        .shadow(theme.shadows.sh_1)
        .show(ui, |ui| {
            ui.set_width(width - 2.0 * px - 2.0);
            ui.set_min_height((min_height - 2.0 * py - 2.0).max(0.0));
            body(ui);
        });
}

/// A panel with a title row: an icon, the title and, at the right, an optional link
/// (`.panel > h2 .sp` and `a.cite`). Returns true when the link was clicked.
pub(super) fn panel(
    ui: &mut Ui,
    theme: &Theme,
    (width, min_height): (f32, f32),
    (icon, title, link): (&str, &str, Option<(&str, NavItem)>),
    body: impl FnOnce(&mut Ui),
) -> bool {
    let mut clicked = false;
    sheet(ui, theme, width, min_height, |ui| {
        let p = &theme.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(icon).size(16.0).color(p.ink_3));
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font(15.0))
                    .color(p.ink),
            );
            if let Some((link, item)) = link {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let response = crate::screens::link_cell(ui, theme, link);
                    clicked = crate::menu::screen_link(&response, item);
                });
            }
        });
        ui.add_space(10.0);
        body(ui);
    });
    clicked
}

/// One column of a table row inside a panel.
#[derive(Clone, Copy)]
pub(super) struct Col {
    /// Width in points; `None` is the one column that takes what is left.
    pub width: Option<f32>,
    /// Right-aligned (numbers).
    pub right: bool,
}

/// A row of a table inside a panel (`.t td`: 10 px side padding, a 1 px rule under it). `draw`
/// fills one cell. Returns the row's response, which senses what `sense` asks.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn table_row(
    ui: &mut Ui,
    p: &Palette,
    cols: &[Col],
    height: f32,
    sense: Sense,
    mut draw: impl FnMut(&mut Ui, usize),
) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    if response.hovered() && sense != Sense::hover() {
        ui.painter().rect_filled(rect, 0.0, p.sheet_2);
    }
    let fixed: f32 = cols.iter().filter_map(|c| c.width).sum();
    let flex = (width - fixed).max(40.0);
    let mut x = rect.left();
    for (i, col) in cols.iter().enumerate() {
        let each = col.width.unwrap_or(flex);
        let cell =
            Rect::from_min_size(pos2(x, rect.top()), vec2(each, height)).shrink2(vec2(10.0, 0.0));
        let layout = if col.right {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        ui.scope_builder(UiBuilder::new().max_rect(cell).layout(layout), |ui| {
            ui.set_clip_rect(cell.intersect(ui.clip_rect()));
            draw(ui, i);
        });
        x += each;
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, p.line),
    );
    response
}
