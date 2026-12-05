//! Draws a terminal grid: one painter call per run of cells that share a style, never markup
//! (rule D5). The text is monospace; colours come from [`TermPalette`].
//!
//! Painter text is invisible to the accessibility tree, so every non-empty row also gets an
//! invisible widget labelled with its text; that is what a screen reader, and the tests, read.

use super::palette::TermPalette;
use egui::{
    Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use kubecortex_core::{TermAttrs, TermCell, TermSize};

/// The font size of the grid (`.term{font-size:12px}`).
const FONT_SIZE: f32 = 12.0;
/// The line height (`.term{line-height:1.6}`).
const LINE_HEIGHT: f32 = 1.6;
/// The most columns or rows a pane is asked to have; a larger pane scrolls nothing and shows
/// blank cells beyond it.
const MAX_CELLS: f32 = 500.0;

/// The size of a cell in the grid's font.
#[derive(Debug, Clone)]
pub(super) struct Metrics {
    /// The cell width.
    pub(super) cell_w: f32,
    /// The row height.
    pub(super) row_h: f32,
    font: FontId,
}

impl Metrics {
    /// The metrics of the monospace font at the grid's size.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn of(ui: &Ui) -> Self {
        let font = FontId::monospace(FONT_SIZE);
        let cell_w = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
        Self {
            cell_w: cell_w.max(1.0),
            row_h: FONT_SIZE * LINE_HEIGHT,
            font,
        }
    }

    /// How many cells fit in `space`.
    #[expect(
        clippy::float_arithmetic,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "layout in points; the value is clamped to 1..=500 first"
    )]
    pub(super) fn cells_in(&self, space: Vec2) -> TermSize {
        let count = |extent: f32, cell: f32| (extent / cell).floor().clamp(1.0, MAX_CELLS) as u16;
        TermSize::new(count(space.x, self.cell_w), count(space.y, self.row_h))
    }

    /// Whole lines in a scroll of `points`, positive towards older lines.
    #[expect(
        clippy::float_arithmetic,
        clippy::cast_possible_truncation,
        reason = "layout in points; a wheel notch is a handful of lines"
    )]
    pub(super) fn lines_in(&self, points: f32) -> isize {
        (points / self.row_h).round().clamp(-1000.0, 1000.0) as isize
    }
}

/// Where the cursor is drawn, and how.
#[derive(Debug, Clone, Copy)]
pub(super) struct CursorAt {
    pub(super) row: u16,
    pub(super) col: u16,
    /// A solid block when the terminal has the keyboard, an outline when it does not.
    pub(super) solid: bool,
}

/// What [`paint`] draws.
pub(super) struct Grid<'a> {
    /// The lines on show, top to bottom.
    pub(super) lines: &'a [Vec<TermCell>],
    /// The cursor, when it is to be drawn.
    pub(super) cursor: Option<CursorAt>,
    /// The id the rows' accessibility widgets hang from.
    pub(super) id: Id,
}

/// The text of a line, without the right halves of wide characters and without trailing blanks.
pub(super) fn line_text(line: &[TermCell]) -> String {
    let text: String = line.iter().filter(|c| !c.is_tail()).map(|c| c.ch).collect();
    text.trim_end().to_owned()
}

/// The colours of one cell: its own, or swapped when inverse, faded when dim.
fn colours(cell: &TermCell, pal: &TermPalette) -> (Color32, Option<Color32>) {
    let mut fg = pal.resolve(cell.fg, pal.fg);
    let mut bg = match cell.bg {
        kubecortex_core::TermColor::Default => None,
        other @ (kubecortex_core::TermColor::Indexed(_) | kubecortex_core::TermColor::Rgb(..)) => {
            Some(pal.resolve(other, pal.bg))
        }
    };
    if cell.attrs.contains(TermAttrs::INVERSE) {
        let back = bg.unwrap_or(pal.bg);
        bg = Some(fg);
        fg = back;
    }
    if cell.attrs.contains(TermAttrs::DIM) {
        fg = pal.dim(fg);
    }
    (fg, bg)
}

/// A run of cells drawn with one style.
struct Run {
    col: u16,
    cells: u16,
    text: String,
    fg: Color32,
    attrs: TermAttrs,
}

/// Draws `grid` into `rect`.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn paint(ui: &Ui, rect: Rect, grid: &Grid<'_>, pal: &TermPalette, m: &Metrics) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg);
    let mut y = rect.top();
    for (index, line) in grid.lines.iter().enumerate() {
        let row = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), m.row_h));
        paint_row(&painter, row, line, pal, m);
        label_row(ui, row, line, grid.id.with(index));
        y += m.row_h;
    }
    if let Some(at) = grid.cursor {
        paint_cursor(&painter, rect, at, grid.lines, pal, m);
    }
}

/// Draws one row: backgrounds first, then the text runs.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_row(
    painter: &egui::Painter,
    row: Rect,
    line: &[TermCell],
    pal: &TermPalette,
    m: &Metrics,
) {
    let x_of = |col: u16| row.left() + f32::from(col) * m.cell_w;
    let mut run: Option<Run> = None;
    let mut runs = Vec::new();
    for (col, cell) in (0_u16..).zip(line) {
        let (fg, bg) = colours(cell, pal);
        if let Some(bg) = bg {
            let rect = Rect::from_min_size(
                Pos2::new(x_of(col), row.top()),
                Vec2::new(m.cell_w, m.row_h),
            );
            painter.rect_filled(rect, 0.0, bg);
        }
        if cell.is_tail() {
            if let Some(open) = run.as_mut() {
                open.cells += 1;
            }
            continue;
        }
        let same = run
            .as_ref()
            .is_some_and(|r| r.fg == fg && r.attrs == cell.attrs && cell.ch.is_ascii());
        if same && let Some(open) = run.as_mut() {
            open.text.push(cell.ch);
            open.cells += 1;
            continue;
        }
        runs.extend(run.take());
        run = Some(Run {
            col,
            cells: 1,
            text: cell.ch.to_string(),
            fg,
            attrs: cell.attrs,
        });
        // A non-ASCII character is its own run, at its own column, so the grid stays aligned
        // whatever width the font gives it.
        if !cell.ch.is_ascii() {
            runs.extend(run.take());
        }
    }
    runs.extend(run);
    for run in runs {
        paint_run(painter, row, &run, m, x_of(run.col));
    }
}

/// Draws one run of text, with bold, underline and strikethrough.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_run(painter: &egui::Painter, row: Rect, run: &Run, m: &Metrics, x: f32) {
    if run.text.trim().is_empty() && !run.attrs.contains(TermAttrs::UNDERLINE) {
        return;
    }
    let at = Pos2::new(x, row.center().y);
    painter.text(at, Align2::LEFT_CENTER, &run.text, m.font.clone(), run.fg);
    if run.attrs.contains(TermAttrs::BOLD) {
        // The monospace font has no bold face; a second pass half a point over thickens it.
        let at = Pos2::new(x + 0.5, at.y);
        painter.text(at, Align2::LEFT_CENTER, &run.text, m.font.clone(), run.fg);
    }
    let width = f32::from(run.cells) * m.cell_w;
    let stroke = Stroke::new(1.0, run.fg);
    if run.attrs.contains(TermAttrs::UNDERLINE) {
        let y = row.center().y + FONT_SIZE * 0.5;
        painter.hline(x..=x + width, y, stroke);
    }
    if run.attrs.contains(TermAttrs::STRIKETHROUGH) {
        painter.hline(x..=x + width, row.center().y, stroke);
    }
}

/// Draws the cursor over its cell: a solid block, or an outline when the terminal does not have
/// the keyboard. The character under a solid block is redrawn in the surface colour.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_cursor(
    painter: &egui::Painter,
    rect: Rect,
    at: CursorAt,
    lines: &[Vec<TermCell>],
    pal: &TermPalette,
    m: &Metrics,
) {
    let min = Pos2::new(
        rect.left() + f32::from(at.col) * m.cell_w,
        rect.top() + f32::from(at.row) * m.row_h,
    );
    let cell = Rect::from_min_size(min, Vec2::new(m.cell_w, m.row_h));
    if at.solid {
        painter.rect_filled(cell, 1.0, pal.fg);
        let under = lines
            .get(usize::from(at.row))
            .and_then(|line| line.get(usize::from(at.col)))
            .map(|c| c.ch)
            .filter(|ch| !ch.is_whitespace() && *ch != '\0');
        if let Some(ch) = under {
            painter.text(
                cell.left_center(),
                Align2::LEFT_CENTER,
                ch,
                m.font.clone(),
                pal.bg,
            );
        }
    } else {
        painter.rect_stroke(
            cell,
            1.0,
            Stroke::new(1.0, pal.fg),
            egui::StrokeKind::Inside,
        );
    }
}

/// An invisible widget over a row, labelled with the row's text.
fn label_row(ui: &Ui, row: Rect, line: &[TermCell], id: Id) {
    let text = line_text(line);
    if text.is_empty() {
        return;
    }
    let response = ui.interact(row, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text.clone()));
}
