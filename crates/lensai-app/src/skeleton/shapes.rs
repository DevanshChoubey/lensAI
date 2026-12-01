//! The shapes of a skeleton: bars, pills, number bars, squares, rings, text and log lines, and
//! the cells of a table. Each paints its base and then the crest over it, from the one
//! screen-space function in [`super::crest`].
#![expect(
    clippy::float_arithmetic,
    reason = "layout and gradient geometry in points, display only (rule A8)"
)]

use super::crest::{self, Tokens};
use super::{Motion, env, note_visible};
use egui::epaint::Mesh;
use egui::{Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, vec2};

/// Which of the two base tones a shape uses (`.sk` and `.sk.b2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// `--sk-base`.
    One,
    /// `--sk-base-2`: pills, buttons and second bars.
    Two,
}

/// Paints one shape: the base (dimmed by the pulse and by `fade`), then the crest over it in
/// full motion.
pub(crate) fn paint(ui: &Ui, rect: Rect, radius: f32, tone: Tone, fade: f32) {
    let ctx = ui.ctx();
    let environment = env(ctx);
    let tokens = Tokens::of(ui.visuals().dark_mode);
    let base = match tone {
        Tone::One => tokens.base,
        Tone::Two => tokens.base_2,
    };
    let opacity = match environment.motion {
        Motion::Full => 1.0,
        Motion::Pulse => crest::pulse_opacity(environment.now),
    };
    let painter = ui.painter();
    #[expect(clippy::cast_possible_truncation, reason = "a radius in points")]
    let corner = egui::CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
    painter.rect_filled(rect, corner, base.gamma_multiply(opacity * fade));
    if environment.motion == Motion::Full {
        overlay(
            painter,
            rect,
            radius,
            ctx.content_rect(),
            environment.now,
            &tokens,
            fade,
        );
    }
    note_visible(ctx);
}

/// The crest over one shape, as a mesh coloured per vertex from the screen-space function.
/// Nothing is drawn when the crest is not over the shape.
fn overlay(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    screen: Rect,
    now: std::time::SystemTime,
    tokens: &Tokens,
    fade: f32,
) {
    let phase = crest::phase(now);
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ]
    .map(|p| crest::gradient_t(p, screen, phase));
    let lowest = corners.iter().copied().fold(f32::INFINITY, f32::min);
    let highest = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if highest < crest::CREST_START || lowest > crest::CREST_END || rect.width() < 1.0 {
        return;
    }
    let colour = |p: Pos2| {
        crest::crest_color(crest::gradient_t(p, screen, phase), tokens).gamma_multiply(fade)
    };
    let radius = radius.min(rect.height() / 2.0);
    let mut mesh = Mesh::default();
    let columns = column_count(rect.width());
    let rows = ((rect.height() / 12.0).ceil().max(1.0)) as u32;
    for i in 0..columns {
        let (x0, x1) = slice(rect, columns, i);
        // A rounded end loses height where the circle bends away: inset by the circle's chord.
        let mid = (x0 + x1) / 2.0;
        let inset = end_inset(rect, radius, mid);
        let (top, bottom) = (rect.top() + inset, rect.bottom() - inset);
        if bottom <= top {
            continue;
        }
        for j in 0..rows {
            #[expect(clippy::cast_precision_loss, reason = "a small row index")]
            let (f0, f1) = (j as f32 / rows as f32, (j + 1) as f32 / rows as f32);
            let (y0, y1) = (top + (bottom - top) * f0, top + (bottom - top) * f1);
            let base = mesh.vertices.len();
            for p in [
                Pos2::new(x0, y0),
                Pos2::new(x1, y0),
                Pos2::new(x1, y1),
                Pos2::new(x0, y1),
            ] {
                mesh.colored_vertex(p, colour(p));
            }
            #[expect(clippy::cast_possible_truncation, reason = "a few hundred vertices")]
            let b = base as u32;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b, b + 2, b + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// How many slices a shape of `width` is cut into: about 3 points each, at most 80.
fn column_count(width: f32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count between 1 and 80"
    )]
    let n = (width / 3.0).ceil().clamp(1.0, 80.0) as u32;
    n
}

/// The `i`th slice's x range.
fn slice(rect: Rect, columns: u32, i: u32) -> (f32, f32) {
    #[expect(clippy::cast_precision_loss, reason = "a count of at most 80")]
    let (a, b, n) = (i as f32, (i + 1) as f32, columns as f32);
    (
        rect.left() + rect.width() * a / n,
        rect.left() + rect.width() * b / n,
    )
}

/// How far the rounded end pulls the top and bottom in at `x`.
fn end_inset(rect: Rect, radius: f32, x: f32) -> f32 {
    let d = (x - rect.left()).min(rect.right() - x);
    if radius <= 0.0 || d >= radius {
        return 0.0;
    }
    let dx = radius - d;
    radius - (radius * radius - dx * dx).max(0.0).sqrt()
}

/// A bar: `width` by `height` points, fully rounded.
pub(crate) fn bar(ui: &mut Ui, width: f32, height: f32, tone: Tone) -> Rect {
    bar_faded(ui, width, height, tone, 1.0)
}

fn bar_faded(ui: &mut Ui, width: f32, height: f32, tone: Tone, fade: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(1.0), height), Sense::hover());
    paint(ui, rect, height / 2.0, tone, fade);
    rect
}

/// A status pill's shape: no status colour (the status is not known).
pub(crate) fn pill(ui: &mut Ui, width: f32) -> Rect {
    bar(ui, width, 18.0, Tone::Two)
}

/// A pill-shaped bar over `rect`, for a badge whose count is not read yet.
pub(crate) fn bar_in(ui: &Ui, rect: Rect) {
    paint(ui, rect, rect.height() / 2.0, Tone::Two, 1.0);
}

/// A short number bar.
pub(crate) fn number(ui: &mut Ui, width: f32) -> Rect {
    bar(ui, width, 9.0, Tone::One)
}

/// A rounded square (a stat icon).
pub(crate) fn square(ui: &mut Ui, size: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint(ui, rect, 9.0, Tone::Two, 1.0);
    rect
}

/// A button's shape: the pane buttons are real disabled buttons, this one is for places where
/// the label is not known.
pub(crate) fn button(ui: &mut Ui, width: f32, radius: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    paint(ui, rect, radius, Tone::Two, 1.0);
    rect
}

/// A gauge ring's track only: no arc, since an arc would be a value.
pub(crate) fn ring(ui: &mut Ui, size: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let tokens = Tokens::of(ui.visuals().dark_mode);
    let environment = env(ui.ctx());
    let opacity = match environment.motion {
        Motion::Full => 1.0,
        Motion::Pulse => crest::pulse_opacity(environment.now),
    };
    let width = size * 0.14;
    ui.painter().circle_stroke(
        rect.center(),
        (size - width) / 2.0,
        Stroke::new(width, tokens.base.gamma_multiply(opacity)),
    );
    note_visible(ui.ctx());
    rect
}

/// A faint shimmer area (a chart's plot area): the crest over a quarter-dim base.
pub(crate) fn area(ui: &mut Ui, rect: Rect) {
    paint(ui, rect, 4.0, Tone::One, 0.45);
}

/// `count` text lines of varying width, optionally indented like code. `seed` shifts the pattern.
pub(crate) fn lines(ui: &mut Ui, count: usize, indent: bool, seed: usize) {
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 9.0;
    for i in 0..count {
        let share = hashed(i + seed, 3, 25, 88) / 100.0;
        let pad = if indent {
            [0.0, 16.0, 16.0, 32.0, 32.0, 48.0, 32.0, 16.0]
                .get(i % 8)
                .copied()
                .unwrap_or(0.0)
        } else {
            0.0
        };
        ui.horizontal(|ui| {
            ui.add_space(pad);
            bar(ui, ((width - pad) * share).max(24.0), 8.0, Tone::One);
        });
    }
}

/// `count` log lines (time, pod, level, message bars), fading out towards the bottom.
pub(crate) fn log_lines(ui: &mut Ui, count: usize) {
    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
    for i in 0..count {
        let fade = fade_at(i, count);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 19.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                bar_faded(ui, 84.0, 9.0, Tone::One, fade);
                bar_faded(ui, 64.0, 9.0, Tone::Two, fade);
                bar_faded(ui, 36.0, 12.0, Tone::Two, fade);
                bar_faded(ui, hashed(i, 5, 140, 420), 9.0, Tone::One, fade);
            },
        );
    }
}

/// How visible row `row` of `rows` is: the mock fades a skeleton table from 40 % of its height
/// to 96 % of it, so the number of bars is never read as a count.
pub(crate) fn fade_at(row: usize, rows: usize) -> f32 {
    if rows < 2 {
        return 1.0;
    }
    #[expect(clippy::cast_precision_loss, reason = "a row index below 100")]
    let at = (row as f32 + 0.5) / rows as f32;
    (1.0 - (at - 0.4) / (0.96 - 0.4)).clamp(0.04, 1.0)
}

/// A repeatable pseudo-random width in `lo..hi` for row `r`, column `c` (the mock's `skW`): the
/// bars read as text without being data, and do not change from frame to frame.
fn hashed(r: usize, c: usize, lo: u32, hi: u32) -> f32 {
    let (r, c) = (u32::try_from(r).unwrap_or(0), u32::try_from(c).unwrap_or(0));
    let h = r.wrapping_add(11).wrapping_mul(2_654_435_761) ^ c.wrapping_add(7).wrapping_mul(40_503);
    #[expect(clippy::cast_precision_loss, reason = "a value below 1000")]
    let unit = ((h >> 8) % 1000) as f32 / 1000.0;
    #[expect(clippy::cast_precision_loss, reason = "a small width")]
    let (lo, hi) = (lo as f32, hi as f32);
    (lo + unit * (hi - lo)).round()
}

/// What shape a table column's cells take, from its header (the mock's `skType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellShape {
    /// A select checkbox.
    Check,
    /// A name: a long bar.
    Name,
    /// A status: a pill, with no status colour.
    Pill,
    /// A number: a short bar.
    Number,
    /// CPU: a thin bar and a number.
    Cpu,
    /// A long text (message, image, selector).
    Long,
    /// Anything else: a medium bar.
    Mid,
    /// Nothing (an action column).
    Nothing,
}

/// The shape for a column with this header text, aligned right or not.
pub(crate) fn cell_shape(title: &str, right: bool) -> CellShape {
    let l = title.trim().to_lowercase();
    let starts = |words: &[&str]| words.iter().any(|w| l.starts_with(w));
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if l.is_empty() {
        CellShape::Nothing
    } else if l == "name" || starts(&["name ", "release", "application", "object"]) {
        CellShape::Name
    } else if right && !l.starts_with("cpu") {
        CellShape::Number
    } else if starts(&[
        "status",
        "phase",
        "ready",
        "health",
        "sync",
        "severity",
        "endpoints",
        "suspended",
        "default",
    ]) {
        CellShape::Pill
    } else if l.starts_with("cpu") {
        CellShape::Cpu
    } else if has(&[
        "message",
        "why",
        "image",
        "hosts",
        "subjects",
        "claim",
        "target",
        "selector",
        "provisioner",
        "ports",
        "schedule",
        "object",
    ]) {
        CellShape::Long
    } else if right
        || starts(&[
            "age",
            "restarts",
            "count",
            "keys",
            "revision",
            "pods",
            "desired",
            "completions",
            "duration",
            "capacity",
            "replicas",
            "memory",
            "up to date",
            "available",
        ])
    {
        CellShape::Number
    } else {
        CellShape::Mid
    }
}

/// Draws one cell of a skeleton table row. `width` is the room in the cell; bars never exceed it.
pub(crate) fn cell(
    ui: &mut Ui,
    shape: CellShape,
    (row, col): (usize, usize),
    rows: usize,
    width: f32,
) {
    let fade = fade_at(row, rows);
    let room = (width - 4.0).max(8.0);
    let w = |lo: u32, hi: u32| hashed(row, col, lo, hi).min(room);
    match shape {
        CellShape::Check => {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            paint(ui, rect, 4.0, Tone::One, fade);
        }
        CellShape::Name => {
            bar_faded(ui, w(130, 240), 10.0, Tone::One, fade);
        }
        CellShape::Pill => {
            bar_faded(ui, w(56, 84), 18.0, Tone::Two, fade);
        }
        CellShape::Number => {
            bar_faded(ui, w(18, 34), 9.0, Tone::One, fade);
        }
        CellShape::Cpu => {
            bar_faded(ui, 28.0_f32.min(room), 9.0, Tone::One, fade);
            bar_faded(ui, 52.0_f32.min(room), 5.0, Tone::Two, fade);
        }
        CellShape::Long => {
            bar_faded(ui, w(120, 280), 9.0, Tone::One, fade);
        }
        CellShape::Mid => {
            bar_faded(ui, w(48, 96), 9.0, Tone::One, fade);
        }
        CellShape::Nothing => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from design/mock/index.html `skType`/`skCell`/`skW`: the name column is
    // a long bar, status a pill, numbers short bars, CPU a thin bar and a number, an empty header
    // nothing; and from NOTES "Wave 18: loading" (rows fade out, owner decision 7).
    #[test]
    fn columns_take_the_shape_of_what_they_hold() {
        assert_eq!(cell_shape("Name", false), CellShape::Name);
        assert_eq!(cell_shape("Status", false), CellShape::Pill);
        assert_eq!(cell_shape("Ready", false), CellShape::Pill);
        assert_eq!(cell_shape("Restarts", true), CellShape::Number);
        assert_eq!(cell_shape("Age", true), CellShape::Number);
        assert_eq!(cell_shape("CPU", false), CellShape::Cpu);
        assert_eq!(cell_shape("Namespace", false), CellShape::Mid);
        assert_eq!(cell_shape("Message", false), CellShape::Long);
        assert_eq!(cell_shape("", false), CellShape::Nothing);
    }

    #[test]
    fn rows_fade_out_towards_the_bottom_and_never_vanish_or_brighten() {
        let fades: Vec<f32> = (0..10).map(|r| fade_at(r, 10)).collect();
        assert!(fades.windows(2).all(|w| w[0] >= w[1]), "{fades:?}");
        assert!((fades[0] - 1.0).abs() < 1e-6);
        assert!(fades[9] < 0.2 && fades[9] >= 0.04, "{fades:?}");
    }

    #[test]
    fn widths_are_repeatable() {
        assert_eq!(hashed(2, 1, 130, 240), hashed(2, 1, 130, 240));
        assert!((130.0..=240.0).contains(&hashed(2, 1, 130, 240)));
    }
}
