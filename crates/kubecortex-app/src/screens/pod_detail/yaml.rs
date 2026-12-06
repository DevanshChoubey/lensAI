//! The YAML tab, read only (`yamlCode` and `.code` in `design/mock/index.html`): monospace, line
//! numbers, keys in the info colour. The text is shown exactly as `kubecortex-api` returned it (rule
//! A9); colouring only styles what is drawn. Only the visible lines are laid out (rule D10).

use super::notice::value_or_notice;
use super::{DetailView, Read};
use crate::theme::{Palette, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Button, FontId, Label, Layout, RichText, ScrollArea, Sense, TextWrapMode, Ui, UiBuilder,
    vec2,
};
use std::ops::Range;

/// A row's height: 12 px text at the mock's 1.7 line height.
const ROW_HEIGHT: f32 = 20.4;
/// Width reserved for the line numbers (`padding-left:54px` in the mock).
const GUTTER: f32 = 54.0;
/// Width of the number itself, right aligned inside the gutter (`width:38px`).
const NUMBER_WIDTH: f32 = 38.0;
/// The advance of one monospace glyph at 12 px (0.6 em), for the scroll width.
const GLYPH_WIDTH: f32 = 7.2;

/// Where each line of the text starts and ends, worked out once per read.
#[derive(Debug, Clone, Default)]
pub(super) struct Lines {
    ranges: Vec<Range<usize>>,
    /// Characters in the longest line, for the horizontal scroll width.
    widest: usize,
}

impl Lines {
    /// Splits `text` at `\n`, keeping byte ranges instead of copies.
    pub(super) fn of(text: &str) -> Self {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (end, _) in text.match_indices('\n') {
            ranges.push(start..end);
            start = end + 1;
        }
        if start < text.len() {
            ranges.push(start..text.len());
        }
        let widest = ranges
            .iter()
            .filter_map(|r| text.get(r.clone()))
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        Self { ranges, widest }
    }

    /// Whether there are no lines (nothing was split yet, or the text is empty).
    pub(super) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}

/// Draws the tab: the YAML, or the state its read is in. `true` when "Edit in full view" was
/// pressed.
pub(super) fn show(
    ui: &mut Ui,
    view: &DetailView<'_>,
    context: (&str, std::time::SystemTime),
    yaml: &Read<String>,
    lines: &Lines,
) -> bool {
    let Some(snapshot) = value_or_notice(ui, &view.theme, yaml, "this pod's YAML", context) else {
        return false;
    };
    let text = snapshot.value.as_str();
    let edit = toolbar(ui, view, text);
    if lines.is_empty() {
        ui.label(
            RichText::new("The server returned an empty document.").color(view.theme.palette.ink_3),
        );
        return edit;
    }
    code(ui, &view.theme, text, lines);
    edit
}

fn toolbar(ui: &mut Ui, view: &DetailView<'_>, text: &str) -> bool {
    let mut edit = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        edit = ui.add(Button::new("Edit in full view")).clicked();
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
        ui.label(
            RichText::new("Read only. Read from the cluster; Refresh reads it again.")
                .color(view.theme.palette.ink_3),
        );
    });
    ui.add_space(8.0);
    edit
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn code(ui: &mut Ui, theme: &Theme, text: &str, lines: &Lines) {
    let p = theme.palette;
    let font = FontId::monospace(12.0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a line count and width in points; display only"
    )]
    let content_width = GUTTER + lines.widest as f32 * GLYPH_WIDTH + 14.0;
    ScrollArea::both()
        .id_salt("pod-detail-yaml")
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, lines.ranges.len(), |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let width = content_width.max(ui.available_width());
            for index in range {
                let Some(line) = lines.ranges.get(index).and_then(|r| text.get(r.clone())) else {
                    continue;
                };
                let (row, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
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
                    egui::pos2(row.left() + GUTTER, row.top()),
                    row.right_bottom(),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(body)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.add(
                            Label::new(highlight(line, &font, &p))
                                .selectable(false)
                                .wrap_mode(TextWrapMode::Extend),
                        );
                    },
                );
            }
        });
}

/// Styles one line: a comment is dim, a `key:` is the info colour, the rest is ink. The text of
/// the job is the line, unchanged (a trailing `\r` is not drawn).
fn highlight(line: &str, font: &FontId, p: &Palette) -> LayoutJob {
    let line = line.trim_end_matches('\r');
    let format = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..TextFormat::default()
    };
    let mut job = LayoutJob::default();
    let (key, rest) = split_key(line);
    if line.trim_start().starts_with('#') {
        job.append(line, 0.0, format(p.ink_3));
    } else {
        job.append(key, 0.0, format(p.info));
        job.append(rest, 0.0, format(p.ink));
    }
    job
}

/// Splits `  - name: value` into (`  - name`, `: value`). A line that is not `key: ...` or `key:`
/// has an empty key part. Splits only on char boundaries.
fn split_key(line: &str) -> (&str, &str) {
    let indent = line.len() - line.trim_start().len();
    let body = line.get(indent..).unwrap_or("");
    let dash = if body.starts_with("- ") { 2 } else { 0 };
    let Some(candidate) = body.get(dash..) else {
        return ("", line);
    };
    let Some(colon) = candidate.find(':') else {
        return ("", line);
    };
    let key = candidate.get(..colon).unwrap_or("");
    let after = candidate.get(colon + 1..).unwrap_or("");
    let plain_key = !key.is_empty() && !key.contains(' ') && !key.starts_with(['"', '\'']);
    if plain_key && (after.is_empty() || after.starts_with(' ')) {
        let cut = indent + dash + colon;
        return (
            line.get(..cut).unwrap_or(""),
            line.get(cut..).unwrap_or(line),
        );
    }
    ("", line)
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived by hand from the line-splitting rule written above: a final newline
    // does not start an empty line, and an empty line in the middle is a line.
    #[test]
    fn lines_split_at_newlines_and_keep_empty_ones() {
        let text = "a: 1\n\nb:\n";
        let lines = Lines::of(text);
        assert_eq!(lines.ranges, vec![0..4, 5..5, 6..8]);
        assert_eq!(lines.widest, 4);
        assert!(Lines::of("").is_empty());
        assert_eq!(Lines::of("x").ranges, vec![0..1]);
    }

    // provenance: derived from YAML 1.2 block mappings: a plain key ends at `:` followed by a
    // space or the end of the line; a list dash and indentation come before it.
    #[test]
    fn keys_are_split_from_values() {
        assert_eq!(split_key("kind: Pod"), ("kind", ": Pod"));
        assert_eq!(split_key("  - name: gateway"), ("  - name", ": gateway"));
        assert_eq!(split_key("labels:"), ("labels", ":"));
        assert_eq!(
            split_key("  image: reg.example.com:5000/x"),
            ("  image", ": reg.example.com:5000/x")
        );
        assert_eq!(split_key("  - plain item"), ("", "  - plain item"));
        assert_eq!(split_key("url: http://x"), ("url", ": http://x"));
        assert_eq!(split_key("  é: ü"), ("  é", ": ü"));
    }

    #[test]
    fn highlighting_never_changes_the_text() {
        let p = crate::theme::Palette::light();
        let font = FontId::monospace(12.0);
        for line in ["a: b", "  # note", "- x", "", "k:v: w", "日本: 語"] {
            assert_eq!(highlight(line, &font, &p).text, line);
        }
    }
}
