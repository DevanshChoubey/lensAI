//! The left pane: the editable text and the diff (`.code` in `design/mock/index.html`). Both have
//! line numbers and the YAML colours of [`super::highlight`]. The editor marks the line a failed
//! check names; the diff colours added and removed lines and lays out only the rows on screen
//! (rule D10), so an object of tens of thousands of lines keeps its frame time.

use super::highlight::{line_job, text_job};
use super::state::Editor;
use crate::theme::Theme;
use egui::text_edit::TextEditOutput;
use egui::{
    Align, Align2, FontId, Frame, Id, Label, Layout, Margin, RichText, ScrollArea, Sense, Shape,
    TextEdit, TextWrapMode, Ui, UiBuilder, pos2, vec2,
};
use kubecortex_core::{DiffKind, DiffLine};

/// A row's height: 12 px text at the mock's 1.7 line height.
const ROW_HEIGHT: f32 = 20.4;
/// Width reserved for the line numbers (`padding-left:54px` in the mock).
const GUTTER: f32 = 54.0;
/// Width of the number itself, right aligned inside the gutter (`width:38px`).
const NUMBER_WIDTH: f32 = 38.0;
/// The advance of one monospace glyph at 12 px (0.6 em), for the scroll width.
const GLYPH_WIDTH: f32 = 7.2;
/// The coloured bar at the left of an added, removed or marked line (`inset 2px 0 0`).
const BAR: f32 = 2.0;

/// What the editor pane did this frame.
pub(super) struct EditOutcome {
    /// The text was changed by the user.
    pub(super) changed: bool,
}

/// The characters in the longest line of `text`, for the scroll width.
fn widest(text: &str) -> usize {
    text.lines().map(str::len).max().unwrap_or(0)
}

#[expect(
    clippy::cast_precision_loss,
    clippy::float_arithmetic,
    reason = "a character count turned into a width in points; layout only (rule A8)"
)]
fn content_width(chars: usize, pane: f32) -> f32 {
    (GUTTER + chars as f32 * GLYPH_WIDTH + 28.0).max(pane)
}

/// The editable text, with its line numbers and the marked line.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn edit_pane(
    ui: &mut Ui,
    theme: &Theme,
    editor: &mut Editor,
    marked: Option<u32>,
    locked: bool,
) -> EditOutcome {
    let p = theme.palette;
    let font = FontId::monospace(12.0);
    let pane = ui.available_size();
    let width = content_width(widest(&editor.text), pane.x);
    let mut changed = false;
    ScrollArea::both()
        .id_salt("yaml-edit")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                let job = text_job(text.as_str(), &font, &p);
                ui.fonts_mut(|fonts| fonts.layout_job(job))
            };
            let mark = ui.painter().add(Shape::Noop);
            // The margin is the frame's: a text edit with no frame draws no margin of its own.
            let framed = Frame::new()
                .inner_margin(Margin {
                    left: 54,
                    right: 14,
                    top: 8,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    TextEdit::multiline(&mut editor.text)
                        .id(Id::new("yaml-editor-text"))
                        .font(font.clone())
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(width - 68.0)
                        .min_size(vec2(width - 68.0, pane.y - 16.0))
                        .lock_focus(true)
                        .interactive(!locked)
                        .layouter(&mut layouter)
                        .show(ui)
                });
            changed = framed.inner.response.changed();
            gutter(ui, &framed.inner, framed.response.rect, theme, marked, mark);
        });
    EditOutcome { changed }
}

/// Draws the line numbers beside the rows and the band behind the marked line.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn gutter(
    ui: &Ui,
    output: &TextEditOutput,
    rect: egui::Rect,
    theme: &Theme,
    marked: Option<u32>,
    mark: egui::layers::ShapeIdx,
) {
    let p = theme.palette;
    let font = FontId::monospace(12.0);
    let origin = output.galley_pos;
    let mut line: u32 = 1;
    let mut starts_line = true;
    for row in &output.galley.rows {
        let top = origin.y + row.rect().min.y;
        if starts_line {
            let right = rect.left() + NUMBER_WIDTH;
            ui.painter().text(
                pos2(right, top + row.height() / 2.0),
                Align2::RIGHT_CENTER,
                line.to_string(),
                font.clone(),
                p.ink_3.gamma_multiply(0.7),
            );
            if marked == Some(line) {
                let band = egui::Rect::from_min_size(
                    pos2(rect.left(), top),
                    vec2(rect.width(), row.height()),
                );
                ui.painter()
                    .set(mark, Shape::rect_filled(band, 0.0, p.warn_soft));
                let bar = egui::Rect::from_min_size(band.min, vec2(BAR, band.height()));
                ui.painter().rect_filled(bar, 0.0, p.bad);
            }
        }
        starts_line = row.ends_with_newline;
        if starts_line {
            line += 1;
        }
    }
}

/// The diff: every line of the object now against what the server would store, the added and
/// removed ones coloured. Only the rows on screen are laid out.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn diff_pane(ui: &mut Ui, theme: &Theme, lines: &[DiffLine], widest_chars: usize) {
    let p = theme.palette;
    let font = FontId::monospace(12.0);
    let pane = ui.available_width();
    let width = content_width(widest_chars, pane);
    // `show_rows` sizes the content with the spacing between rows: none, as the rows touch.
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ScrollArea::both()
        .id_salt("yaml-diff")
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, lines.len(), |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for index in range {
                let Some(line) = lines.get(index) else {
                    continue;
                };
                let (row, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
                let band = match line.kind {
                    DiffKind::Added => Some((p.ok_soft, p.ok)),
                    DiffKind::Removed => Some((p.bad_soft, p.bad)),
                    DiffKind::Same => None,
                };
                if let Some((fill, bar)) = band {
                    ui.painter().rect_filled(row, 0.0, fill);
                    let edge = egui::Rect::from_min_size(row.min, vec2(BAR, ROW_HEIGHT));
                    ui.painter().rect_filled(edge, 0.0, bar);
                }
                let number = egui::Rect::from_min_size(row.min, vec2(NUMBER_WIDTH, ROW_HEIGHT));
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(number)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.add(
                            Label::new(
                                RichText::new((index + 1).to_string())
                                    .font(font.clone())
                                    .color(p.ink_3.gamma_multiply(0.7)),
                            )
                            .selectable(false),
                        );
                    },
                );
                let body = egui::Rect::from_min_max(
                    pos2(row.left() + GUTTER, row.top()),
                    row.right_bottom(),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(body)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.add(
                            Label::new(line_job(&line.text, &font, &p))
                                .selectable(false)
                                .wrap_mode(TextWrapMode::Extend),
                        );
                    },
                );
            }
        });
}
