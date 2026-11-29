//! A virtualised, read-only block of lines (`.code` in `design/mock/index.html`): monospace,
//! line numbers, added and removed lines on soft green and red with a 2 px bar (rule D10: only
//! the lines in view are laid out). Used by the Diff, Values and Notes tabs.
//!
//! The lines are borrowed from the engine's answer for the frame and are drawn as labels that
//! cannot be selected, so the Values tab offers no way to copy a value out of the app (rule D7).

use crate::theme::{Palette, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, FontId, Label, Layout, Rect, RichText, ScrollArea, Sense, TextWrapMode, Ui, UiBuilder,
    vec2,
};
use std::borrow::Cow;

/// A line's row height: 12 px text at the mock's 1.7 line height.
const ROW_HEIGHT: f32 = 20.4;
/// Width reserved for the line numbers (`padding-left:54px`).
const GUTTER: f32 = 54.0;
/// Width of the number itself, right aligned in the gutter (`width:38px`).
const NUMBER_WIDTH: f32 = 38.0;

/// How a line is drawn (`.l`, `.l.add`, `.l.del`, `.l .c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    Plain,
    Added,
    Removed,
    /// A comment, a heading or a redaction: dim.
    Dim,
    /// A line of YAML values: keys in the info colour, strings green, numbers in the accent.
    Yaml,
}

/// One line: its style, a marker in front (`+`, `-` or spaces) and its text. Body lines borrow
/// the engine's text; only the few heading lines are built.
#[derive(Debug, Clone)]
pub(super) struct Line<'a> {
    pub(super) style: Style,
    pub(super) prefix: &'static str,
    pub(super) text: Cow<'a, str>,
}

impl<'a> Line<'a> {
    /// A line of `text` borrowed as it is.
    pub(super) fn of(style: Style, text: &'a str) -> Self {
        Self {
            style,
            prefix: "",
            text: Cow::Borrowed(text),
        }
    }

    /// A line with a marker before the borrowed `text`.
    pub(super) fn marked(style: Style, prefix: &'static str, text: &'a str) -> Self {
        Self {
            style,
            prefix,
            text: Cow::Borrowed(text),
        }
    }

    /// A line built here, for a heading.
    pub(super) fn built(style: Style, text: String) -> Self {
        Self {
            style,
            prefix: "",
            text: Cow::Owned(text),
        }
    }
}

/// The advance of one monospace glyph at 12 px (0.6 em), for the scroll width.
const GLYPH_WIDTH: f32 = 7.2;

/// Draws `lines` in a scroll area of its own. `id` keeps this block's scroll offset apart. A long
/// line scrolls sideways; it is never cut or wrapped.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(ui: &mut Ui, theme: &Theme, id: &str, lines: &[Line<'_>]) {
    let p = theme.palette;
    let font = FontId::monospace(12.0);
    let widest = lines
        .iter()
        .map(|l| l.prefix.len() + l.text.chars().count())
        .max()
        .unwrap_or(0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a character count to points; display only"
    )]
    let content_width = GUTTER + widest as f32 * GLYPH_WIDTH + 14.0;
    ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, lines.len(), |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let width = content_width.max(ui.available_width());
            for index in range {
                let Some(line) = lines.get(index) else {
                    continue;
                };
                let (row, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
                paint_background(ui, &p, row, line.style);
                let number = Rect::from_min_size(row.min, vec2(NUMBER_WIDTH, ROW_HEIGHT));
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
                let body = Rect::from_min_max(
                    egui::pos2(row.left() + GUTTER, row.top()),
                    row.right_bottom(),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(body)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.add(
                            Label::new(job(line, &font, &p))
                                .selectable(false)
                                .wrap_mode(TextWrapMode::Extend),
                        );
                    },
                );
            }
        });
}

fn paint_background(ui: &Ui, p: &Palette, row: Rect, style: Style) {
    let (fill, bar) = match style {
        Style::Added => (p.ok_soft, p.ok),
        Style::Removed => (p.bad_soft, p.bad),
        Style::Plain | Style::Dim | Style::Yaml => return,
    };
    ui.painter().rect_filled(row, 0.0, fill);
    ui.painter().rect_filled(
        Rect::from_min_size(row.min, vec2(2.0, row.height())),
        0.0,
        bar,
    );
}

fn job(line: &Line<'_>, font: &FontId, p: &Palette) -> LayoutJob {
    let format = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..TextFormat::default()
    };
    let mut job = LayoutJob::default();
    let text = line.text.as_ref();
    job.append(line.prefix, 0.0, format(p.ink_3));
    match line.style {
        Style::Plain | Style::Added | Style::Removed => job.append(text, 0.0, format(p.ink)),
        Style::Dim => job.append(text, 0.0, format(p.ink_3)),
        Style::Yaml => {
            let (key, value) = split_value(text);
            job.append(key, 0.0, format(p.info));
            if let Some(value) = value {
                job.append(": ", 0.0, format(p.ink));
                let color = if is_number(value) { p.accent } else { p.ok };
                job.append(value, 0.0, format(color));
            }
        }
    }
    job
}

/// Splits `  host: value` into (`  host`, Some(`value`)); `image:` into (`image`, None); a line
/// with no `key:` is all key part (drawn in the key colour, unchanged).
pub(super) fn split_value(text: &str) -> (&str, Option<&str>) {
    let Some(colon) = text.find(':') else {
        return (text, None);
    };
    let (key, rest) = text.split_at(colon);
    let value = rest.get(1..).unwrap_or("").trim_start();
    (key, (!value.is_empty()).then_some(value))
}

/// Whether a value is a whole number (the mock's `/^[0-9]+$/`).
fn is_number(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from the mock's helmValues, which prints `key:` in .k, a whole-number
    // value in .n and any other value in .s, with a space between key and value.
    #[test]
    fn values_split_into_key_and_value() {
        assert_eq!(split_value("replicaCount: 3"), ("replicaCount", Some("3")));
        assert_eq!(split_value("image:"), ("image", None));
        assert_eq!(split_value("  tag: 7.0.0"), ("  tag", Some("7.0.0")));
        assert_eq!(
            split_value("  url: https://m.example.com/x"),
            ("  url", Some("https://m.example.com/x"))
        );
        assert_eq!(split_value("no colon"), ("no colon", None));
        assert!(is_number("3") && !is_number("7.0.0") && !is_number(""));
    }
}
