//! Drawing the rows of the log list: a line (one row of fixed height, or wrapped over several
//! lines of the same height) and the dropped-lines marker (`.logs .ln` and `.logs .drop` in the
//! mock).

use super::buffer::Row;
use super::dropped_words;
use super::filter::{Level, LevelHit};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, CornerRadius, FontId, Label, Layout, Rect, Response, RichText, Sense, Shape, Stroke,
    TextWrapMode, Ui, UiBuilder, vec2,
};

/// Height of one line of text: 12 px monospace at the mock's 1.6 line height (`.logs`), in whole
/// pixels so rows do not blur.
pub(super) const LINE_HEIGHT: f32 = 19.0;

/// A one-line row's height: a line plus the 1 px padding above and below (`.logs .ln`).
pub(super) const ROW_HEIGHT: f32 = 21.0;

/// Side margin of rows, matching the toolbar above the list.
pub(super) const SIDE: f32 = 24.0;

/// Width of the level column, as in the mock.
const LEVEL_COLUMN: f32 = 64.0;

/// Room inside a row's tint on each side (`.ln{padding:1px 24px}` is the SIDE; this is the text's
/// inset from the tint).
const TEXT_INSET: f32 = 6.0;

/// A level's colour (`.lv.*`).
fn level_color(level: Option<Level>, p: &Palette) -> egui::Color32 {
    match level {
        Some(Level::Fatal | Level::Error) => p.bad,
        Some(Level::Warn) => p.warn,
        Some(Level::Info | Level::Debug) | None => p.ink_3,
    }
}

/// How many bytes of a row's text are its time, pod and container.
fn lead(row: &Row) -> usize {
    match row {
        Row::Line {
            shown: Some(shown), ..
        } => shown.lead,
        Row::Line { shown: None, .. } | Row::Dropped(_) => 0,
    }
}

/// A row's text as what stands before the level, the level word, the message and the level.
/// `None` is a line that is only a message.
fn parts(row: &Row) -> Option<(&str, &str, &str, Option<Level>)> {
    let (text, lead) = (row.text(), lead(row));
    match row {
        Row::Line {
            level: Some(hit), ..
        } => Some((
            text.get(..hit.range.start)?,
            text.get(hit.range.clone())?,
            text.get(hit.range.end..)?,
            Some(hit.level),
        )),
        Row::Line { .. } if lead > 0 => Some((text.get(..lead)?, "", text.get(lead..)?, None)),
        Row::Line { .. } | Row::Dropped(_) => None,
    }
}

/// Appends what stands before the level, dim, with the pod's name in its own colour.
fn lead_into(
    job: &mut LayoutJob,
    before: &str,
    (row, p): (&Row, &Palette),
    format: impl Fn(egui::Color32) -> TextFormat,
) {
    let pod = match row {
        Row::Line {
            shown: Some(shown), ..
        } => shown.pod.as_ref(),
        Row::Line { shown: None, .. } | Row::Dropped(_) => None,
    };
    let cut = pod.and_then(|(at, colour)| {
        let (start, end) = (at.start, at.end);
        Some((
            before.get(..start)?,
            before.get(start..end)?,
            before.get(end..)?,
            *colour,
        ))
    });
    let Some((time, name, rest, colour)) = cut else {
        job.append(before, 0.0, format(p.ink_3));
        return;
    };
    job.append(time, 0.0, format(p.ink_3));
    job.append(name, 0.0, format(p.series_color(colour)));
    job.append(rest, 0.0, format(p.ink_3));
}

/// Only a JSON line takes a click.
fn sense(row: &Row) -> Sense {
    if row.json().is_some() {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// The opened JSON line under its row (the mock's `.jx24`).
pub(super) fn draw_open(ui: &mut Ui, p: &Palette, text: &str) {
    egui::Frame::new()
        .outer_margin(egui::Margin::symmetric(24, 4))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .fill(p.sheet_2)
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = RichText::new(text)
                .font(FontId::monospace(12.0))
                .color(p.ink);
            ui.add(Label::new(text).wrap().selectable(true));
        });
}

/// The width of one monospace glyph at the log font (the same for every glyph).
pub(super) fn glyph_width(ui: &Ui) -> f32 {
    ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(12.0), 'M'))
}

/// How many text lines the row `row` takes when wrapped to `width` points (the row's own width,
/// side margins included). An estimate from the byte length (exact for ASCII) that sizes the
/// scroll extent; a drawn row uses its laid-out height.
#[expect(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "wrapping geometry in points (rule A8); the count is floored and at least 1"
)]
pub(super) fn estimated_lines(row: &Row, width: f32, glyph: f32) -> usize {
    let Row::Line { level, .. } = row else {
        return 1;
    };
    let (text, lead) = (row.text(), lead(row));
    let inner = width - 2.0 * (SIDE + TEXT_INSET);
    let before = match level {
        Some(hit) => text.get(..hit.range.start),
        None => text.get(..lead).filter(|lead| !lead.is_empty()),
    };
    let start = message_x(before, glyph, inner).unwrap_or(0.0);
    let per_line = (((inner - start) / glyph).floor().max(1.0)) as usize;
    let message = match level {
        Some(hit) => text.len().saturating_sub(hit.range.end),
        None => text.len().saturating_sub(lead),
    };
    message.div_ceil(per_line).max(1)
}

/// Where the message starts inside the row: after the timestamp (`before`, the text ahead of the
/// level word) and the level column. `None` is a line with no level.
#[expect(
    clippy::float_arithmetic,
    reason = "column geometry in points (rule A8)"
)]
fn message_x(before: Option<&str>, glyph: f32, inner: f32) -> Option<f32> {
    // A very narrow list gives the message at least half the row.
    before.map(|b| (glyph * chars(b) + LEVEL_COLUMN).min(inner / 2.0))
}

/// The outline of a rounded rectangle as points, for a dashed border.
#[expect(clippy::float_arithmetic, reason = "arc geometry in points (rule A8)")]
fn rounded_path(r: Rect, radius: f32) -> Vec<egui::Pos2> {
    const STEPS: u16 = 6;
    let corners = [
        (r.right_top() + vec2(-radius, radius), -90.0_f32),
        (r.right_bottom() + vec2(-radius, -radius), 0.0),
        (r.left_bottom() + vec2(radius, -radius), 90.0),
        (r.left_top() + vec2(radius, radius), 180.0),
    ];
    let mut path = Vec::new();
    for (centre, start) in corners {
        for step in 0..=STEPS {
            let angle = (start + 90.0 * f32::from(step) / f32::from(STEPS)).to_radians();
            path.push(centre + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    if let Some(first) = path.first().copied() {
        path.push(first);
    }
    path
}

/// The dropped-lines marker, drawn in `rect` (one row high).
fn draw_marker(ui: &mut Ui, p: &Palette, rect: Rect, dropped: u64) {
    let inset = Rect::from_min_max(rect.min + vec2(SIDE, 0.0), rect.max - vec2(SIDE, 0.0));
    let marker = inset.shrink2(vec2(0.0, 2.0));
    ui.painter()
        .rect_filled(marker, CornerRadius::same(6), p.warn_soft);
    ui.painter().add(Shape::dashed_line(
        &rounded_path(marker, 6.0),
        Stroke::new(1.0, p.warn),
        4.0,
        3.0,
    ));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(marker.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.add(
                Label::new(
                    RichText::new(dropped_words(dropped))
                        .size(12.0)
                        .color(p.warn),
                )
                .selectable(false)
                .truncate(),
            );
        },
    );
}

/// The tint behind a line: fatal and error lines are tinted, others only on hover.
fn paint_tint(ui: &Ui, p: &Palette, inset: Rect, level: Option<&LevelHit>, hovered: bool) {
    let tint = match level.map(|hit| hit.level) {
        Some(Level::Fatal) => Some(p.bad_soft),
        Some(Level::Error) => Some(p.bad_soft.gamma_multiply(0.5)),
        Some(Level::Warn | Level::Info | Level::Debug) | None => None,
    };
    if let Some(tint) = tint {
        ui.painter().rect_filled(inset, 0, tint);
    } else if hovered {
        ui.painter().rect_filled(inset, 0, p.sheet_2);
    }
}

/// One row on one line: a line cut at the right edge with an ellipsis, or the dropped marker.
pub(super) fn draw_row(ui: &mut Ui, p: &Palette, row: &Row) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense(row));
    match row {
        Row::Dropped(n) => draw_marker(ui, p, rect, *n),
        Row::Line { level, .. } => {
            let inset = Rect::from_min_max(rect.min + vec2(SIDE, 0.0), rect.max - vec2(SIDE, 0.0));
            paint_tint(ui, p, inset, level.as_ref(), response.hovered());
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inset.shrink2(vec2(TEXT_INSET, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    let job = line_job(ui, row, p);
                    ui.add(
                        Label::new(job)
                            .selectable(false)
                            .wrap_mode(TextWrapMode::Truncate),
                    );
                },
            );
        }
    }
    response
}

/// One row wrapped over as many lines as it needs, the message continuing under its first
/// letter (the mock's `grid-template-columns` and `white-space:pre-wrap`).
#[expect(
    clippy::float_arithmetic,
    reason = "wrapping geometry in points (rule A8)"
)]
pub(super) fn draw_wrapped_row(ui: &mut Ui, p: &Palette, row: &Row) -> Response {
    let Row::Line { level, .. } = row else {
        return draw_row(ui, p, row);
    };
    let width = ui.available_width();
    let inner = width - 2.0 * (SIDE + TEXT_INSET);
    let glyph = glyph_width(ui);
    let (prefix, message, x) = split(row, p, ui, glyph, inner);
    let prefix = prefix.map(|job| ui.fonts_mut(|f| f.layout_job(job)));
    let message = ui.fonts_mut(|f| f.layout_job(wrapped(message, (inner - x).max(glyph))));
    let lines_h = message
        .size()
        .y
        .max(prefix.as_ref().map_or(0.0, |g| g.size().y));
    let height = lines_h + (ROW_HEIGHT - LINE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense(row));
    // Painted text is not in the accessibility tree by itself: say what the row reads.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, row.text()));
    let inset = Rect::from_min_max(rect.min + vec2(SIDE, 0.0), rect.max - vec2(SIDE, 0.0));
    paint_tint(ui, p, inset, level.as_ref(), response.hovered());
    let top = inset.min + vec2(TEXT_INSET, (ROW_HEIGHT - LINE_HEIGHT) / 2.0);
    if let Some(prefix) = prefix {
        ui.painter().galley(top, prefix, p.ink);
    }
    ui.painter().galley(top + vec2(x, 0.0), message, p.ink);
    response
}

/// The message as a job that wraps at `width`, breaking inside a word when it must (a JSON line
/// has no spaces to break at).
fn wrapped(mut job: LayoutJob, width: f32) -> LayoutJob {
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: usize::MAX,
        break_anywhere: true,
        overflow_character: None,
    };
    job
}

fn format(color: egui::Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::monospace(12.0),
        color,
        line_height: Some(LINE_HEIGHT),
        ..TextFormat::default()
    }
}

#[expect(
    clippy::float_arithmetic,
    reason = "column geometry in points (rule A8)"
)]
/// A line split for the wrapped layout: the dim timestamp and coloured level word (if there is a
/// level), the message job, and the x the message starts at.
fn split(
    row: &Row,
    p: &Palette,
    ui: &Ui,
    glyph: f32,
    inner: f32,
) -> (Option<LayoutJob>, LayoutJob, f32) {
    let memory = egui::Id::new("pod-logs-wrapped-message-x");
    let text = row.text();
    let mut message = LayoutJob::default();
    if let Some((before, word, after, level)) = parts(row) {
        let x = message_x(Some(before), glyph, inner).unwrap_or(0.0);
        ui.data_mut(|d| d.insert_temp(memory, x));
        let mut prefix = LayoutJob::default();
        lead_into(&mut prefix, before, (row, p), format);
        prefix.append(word, 0.0, format(level_color(level, p)));
        message.append(after.trim_start(), 0.0, format(p.ink));
        (Some(prefix), message, x)
    } else {
        let x = ui
            .data(|d| d.get_temp::<f32>(memory))
            .unwrap_or(0.0)
            .min(inner / 2.0);
        message.append(text, 0.0, format(p.ink));
        (None, message, x)
    }
}

/// A char count as a multiplier (lines are short; saturates).
fn chars(s: &str) -> f32 {
    f32::from(u16::try_from(s.chars().count()).unwrap_or(u16::MAX))
}

/// The line as styled text: anything before the level word dim (a timestamp), the level word in
/// its colour in a fixed-width column, the message after it in ink. The job's text is the line,
/// unchanged: the column is leading space on the message section, not characters. A line with no
/// level leaves the column empty and starts at the message's x.
#[expect(
    clippy::float_arithmetic,
    reason = "column geometry in points (rule A8)"
)]
fn line_job(ui: &Ui, row: &Row, p: &Palette) -> LayoutJob {
    let text = row.text();
    let font = FontId::monospace(12.0);
    let format = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..TextFormat::default()
    };
    let memory = egui::Id::new("pod-logs-message-x");
    let mut job = LayoutJob::default();
    if let Some((before, word, after, level)) = parts(row) {
        let glyph = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let word_width = glyph * chars(word);
        ui.data_mut(|d| {
            d.insert_temp(memory, glyph * chars(before) + LEVEL_COLUMN);
        });
        lead_into(&mut job, before, (row, p), format);
        job.append(word, 0.0, format(level_color(level, p)));
        // The message starts at the same x on every row: the spaces that already separate it from
        // the level word count towards the column.
        let gap = chars(
            after
                .get(..after.len() - after.trim_start().len())
                .unwrap_or(""),
        );
        let lead = (LEVEL_COLUMN - word_width - glyph * gap).max(0.0);
        job.append(after, lead, format(p.ink));
    } else {
        let offset = ui.data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0);
        job.append(text, offset, format(p.ink));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn row(text: &str, level: Option<LevelHit>) -> Row {
        Row::Line {
            line: Arc::new(kubecortex_core::LogLine {
                seq: 1,
                text: text.to_owned(),
                from: None,
            }),
            level,
            shown: None,
        }
    }

    // derived: a row 1000 pt wide loses 2 x (24 + 6) = 60 pt to the side margin and the text
    // inset, leaving 940 pt. At 7 pt a glyph that is floor(940 / 7) = 134 characters a line, so a
    // 2,000-byte line with no level takes ceil(2000 / 134) = ceil(14.93) = 15 lines.
    #[test]
    fn a_long_line_with_no_level_takes_its_length_over_the_columns() {
        let text = "a".repeat(2000);
        assert_eq!(estimated_lines(&row(&text, None), 1000.0, 7.0), 15);
    }

    // derived: a short line is one line, however wide the list.
    #[test]
    fn a_short_line_takes_one_line() {
        assert_eq!(estimated_lines(&row("GET /healthz", None), 1000.0, 7.0), 1);
    }

    // derived: with the 13-character stamp "14:05:05.002 " ahead of the level word, the message
    // starts at 7 x 13 + 64 (the level column) = 155 pt, leaving 940 - 155 = 785 pt, which is
    // floor(785 / 7) = 112 characters a line. A 500-byte message takes ceil(500 / 112) = 5 lines.
    #[test]
    fn a_message_after_the_level_column_wraps_in_what_is_left() {
        let text = format!("14:05:05.002 WARN {}", "b".repeat(500));
        let hit = LevelHit {
            level: Level::Warn,
            range: 13..17,
        };
        // The bytes after the level word are the space and the 500 message bytes: 501 in all, so
        // ceil(501 / 112) = 5 as well.
        assert_eq!(estimated_lines(&row(&text, Some(hit)), 1000.0, 7.0), 5);
    }

    // derived: the dropped marker is one row high.
    #[test]
    fn the_dropped_marker_takes_one_line() {
        assert_eq!(estimated_lines(&Row::Dropped(40), 1000.0, 7.0), 1);
    }

    // derived: a list narrower than its margins still gives a line one column, never zero, so the
    // estimate cannot divide by zero or return zero lines.
    #[test]
    fn a_tiny_width_still_gives_at_least_one_column() {
        assert_eq!(estimated_lines(&row("abcd", None), 10.0, 7.0), 4);
    }
}
