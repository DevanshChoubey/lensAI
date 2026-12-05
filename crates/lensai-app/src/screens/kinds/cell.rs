//! A [`Cell`] as a widget, by variant only (rule C5): the UI never compares a number or works a
//! state out. Text is text, a count or status is a pill in the tone the converter chose, a time is
//! an age, a duration is a duration, `None` is "none" and `Unknown` says why.

use super::words::pill_tone;
use crate::screens::name_cell::name_cell;
use crate::screens::pill::pill;
use crate::screens::{text_cell, text_cell_response};
use crate::theme::Palette;
use egui::{Response, RichText, Ui};
use lensai_core::{Cell, age_since, human_age};
use std::time::SystemTime;

/// What `Unknown` shows when its reason is empty: never a blank cell (rule A1).
const NO_REASON: &str = "unknown";

/// Draws the Name column's cell: the object's name in the medium weight the mock gives `.nm`
/// (`font-weight:500`; the nearest face the theme has is the semibold one). Anything but text is
/// [`draw`].
pub(in crate::screens) fn draw_name(ui: &mut Ui, p: &Palette, now: SystemTime, cell: &Cell) {
    match cell {
        Cell::Text(text) => {
            name_cell(ui, text, crate::theme::semibold_font(13.0), p.ink);
        }
        Cell::Count { .. }
        | Cell::Status { .. }
        | Cell::Number(_)
        | Cell::Time(_)
        | Cell::Duration(_)
        | Cell::None
        | Cell::Unknown { .. } => draw(ui, p, now, cell),
    }
}

/// What a pill has beside its words: its margins, the dot and the gap after it.
const PILL_SIDES: f32 = 28.0;

/// Draws one cell where there is no column to clip it to (the detail panel's facts and tables):
/// text is shown in full instead of cut with an ellipsis. Everything else is [`draw`].
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn draw_full(ui: &mut Ui, p: &Palette, now: SystemTime, cell: &Cell) {
    match cell {
        Cell::Text(text) => {
            ui.add(egui::Label::new(RichText::new(text).color(p.ink)).extend());
        }
        Cell::Status { tone, label } => {
            // A grid gives a cell the width it had before: a pill would stay cut.
            let font = crate::theme::semibold_font(12.0);
            let words = ui.painter().layout_no_wrap(label.clone(), font, p.ink);
            let size = egui::vec2(words.size().x.ceil() + PILL_SIDES, 21.0);
            ui.allocate_ui(size, |ui| pill(ui, p, pill_tone(*tone), label));
        }
        Cell::Count { .. }
        | Cell::Number(_)
        | Cell::Time(_)
        | Cell::Duration(_)
        | Cell::None
        | Cell::Unknown { .. } => draw(ui, p, now, cell),
    }
}

/// Draws one cell.
pub(in crate::screens) fn draw(ui: &mut Ui, p: &Palette, now: SystemTime, cell: &Cell) {
    match cell {
        Cell::Text(text) => {
            text_cell_response(ui, RichText::new(text).color(p.ink)).on_hover_text(text);
        }
        Cell::Number(n) => {
            text_cell(ui, RichText::new(n.to_string()).color(p.ink));
        }
        Cell::Count { have, want, tone } => {
            pill(ui, p, pill_tone(*tone), &format!("{have}/{want}"));
        }
        Cell::Status { tone, label } => {
            pill(ui, p, pill_tone(*tone), label);
        }
        Cell::Time(at) => {
            text_cell(ui, RichText::new(age_since(*at, now)).color(p.ink));
        }
        Cell::Duration(length) => {
            text_cell(ui, RichText::new(human_age(*length)).color(p.ink));
        }
        Cell::None => {
            text_cell(ui, RichText::new("none").color(p.ink_3));
        }
        Cell::Unknown { reason } => {
            unknown(ui, p, reason);
        }
    }
}

/// An `Unknown` cell: its reason, muted, so a missing figure is never read as zero.
fn unknown(ui: &mut Ui, p: &Palette, reason: &str) -> Response {
    let text = if reason.is_empty() { NO_REASON } else { reason };
    text_cell_response(ui, RichText::new(text).color(p.ink_3)).on_hover_text(text)
}
