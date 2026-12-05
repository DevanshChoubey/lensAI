//! Where a chart's marks go (Wave 16 phase 1): a pure function of the [`ChartModel`] and the
//! plot rectangle, so the painter only strokes what this returns and the tests check the
//! geometry without a frame. Values stay integers in the model; floats here are layout in points
//! only (rule A8).

use egui::{Pos2, Rect, pos2};
use kubecortex_api::{ChartModel, GapKind, GapSpan};

/// The short tag a gap shows when its full tag does not fit (Wave 19, U16).
pub(crate) const SHORT_GAP: &str = "no data";

/// The plot area and the window it maps.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Plot {
    /// Where the plot is drawn.
    pub rect: Rect,
    /// The window's start, Unix milliseconds (the left edge).
    pub start_millis: i64,
    /// The window's end, Unix milliseconds (the right edge).
    pub end_millis: i64,
    /// The value at the top edge, in the model's unit.
    pub y_max: i64,
}

impl Plot {
    /// The plot of `model` in `rect`.
    pub(crate) fn of(model: &ChartModel, rect: Rect) -> Self {
        Self {
            rect,
            start_millis: model.start_millis,
            end_millis: model.end_millis,
            y_max: model.y_max,
        }
    }

    /// The x of a time, clamped to the plot.
    #[expect(
        clippy::float_arithmetic,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "layout in points (rule A8)"
    )]
    pub(crate) fn x(&self, at_millis: i64) -> f32 {
        let span = self.end_millis.saturating_sub(self.start_millis).max(1);
        let offset = at_millis.saturating_sub(self.start_millis).clamp(0, span);
        let fraction = offset as f64 / span as f64;
        self.rect.left() + self.rect.width() * fraction as f32
    }

    /// The y of a value, clamped to the plot (the axis top is above every drawn value).
    #[expect(
        clippy::float_arithmetic,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "layout in points (rule A8)"
    )]
    pub(crate) fn y(&self, value: i64) -> f32 {
        let top = self.y_max.max(1);
        let fraction = value.clamp(0, top) as f64 / top as f64;
        self.rect.bottom() - self.rect.height() * fraction as f32
    }

    /// The time under an x (clamped to the window); the model picks the nearest sample time.
    #[expect(
        clippy::float_arithmetic,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "layout in points (rule A8): a pointer position back to a time"
    )]
    pub(crate) fn time_at(&self, x: f32) -> i64 {
        let width = self.rect.width().max(1.0);
        let fraction = f64::from(((x - self.rect.left()) / width).clamp(0.0, 1.0));
        let span = self.end_millis.saturating_sub(self.start_millis).max(0);
        self.start_millis
            .saturating_add((span as f64 * fraction).round() as i64)
    }
}

/// A hatched missing run and its tag.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GapMark {
    /// The hatched area (full plot height).
    pub rect: Rect,
    /// "no data before 13:07" or "no samples 13:21–13:27": the full tag. Whether it fits, or is
    /// shortened to [`SHORT_GAP`] or hidden, is decided where text can be measured
    /// ([`fit_gap_label`]).
    pub label: String,
}

/// Where every mark of a chart goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    /// Per drawn line, per run, the polyline. Two runs are never joined; a step chart's
    /// polyline goes across, then up or down, at each sample.
    pub lines: Vec<Vec<Vec<Pos2>>>,
    /// The missing runs.
    pub gaps: Vec<GapMark>,
    /// The value ticks: y and value.
    pub y_ticks: Vec<(f32, i64)>,
    /// The time ticks: x and time.
    pub x_ticks: Vec<(f32, i64)>,
}

/// The full tag of a missing run. `hm` formats a time as the axis does.
pub(crate) fn gap_label(gap: &GapSpan, step_millis: i64, hm: &dyn Fn(i64) -> String) -> String {
    match gap.kind {
        GapKind::NoDataBefore(_) => format!(
            "no data before {}",
            hm(gap.last_missing_millis.saturating_add(step_millis))
        ),
        GapKind::Inside => format!(
            "no samples {}\u{2013}{}",
            hm(gap.first_missing_millis),
            hm(gap.last_missing_millis)
        ),
    }
}

/// The tag a gap `room` points wide shows: the full tag when it fits, else "no data", else none
/// (Wave 19, U16: a tag that no longer fits its gap shortens, then hides). `width_of` measures a
/// text in points.
pub(crate) fn fit_gap_label(
    full: &str,
    room: f32,
    width_of: &dyn Fn(&str) -> f32,
) -> Option<String> {
    if width_of(full) <= room {
        Some(full.to_owned())
    } else if width_of(SHORT_GAP) <= room {
        Some(SHORT_GAP.to_owned())
    } else {
        None
    }
}

/// Lays `model` out in `rect`. `hm` formats a time for the gap tags.
pub(crate) fn layout(model: &ChartModel, rect: Rect, hm: &dyn Fn(i64) -> String) -> Geometry {
    let plot = Plot::of(model, rect);
    let lines = model
        .lines
        .iter()
        .map(|line| {
            line.runs
                .iter()
                .map(|run| polyline(&plot, run, model.steps))
                .collect()
        })
        .collect();
    let gaps = model
        .gaps
        .iter()
        .map(|gap| {
            let left = plot.x(gap.from_millis);
            let right = plot.x(gap.to_millis).max(left);
            GapMark {
                rect: Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom())),
                label: gap_label(gap, model.step_millis, hm),
            }
        })
        .collect();
    Geometry {
        lines,
        gaps,
        y_ticks: model.y_ticks.iter().map(|v| (plot.y(*v), *v)).collect(),
        x_ticks: model.x_ticks.iter().map(|t| (plot.x(*t), *t)).collect(),
    }
}

/// One run's polyline: straight between samples, or across then up or down for a step chart.
fn polyline(plot: &Plot, run: &[kubecortex_core::MetricPoint], steps: bool) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::with_capacity(run.len().saturating_mul(2));
    for point in run {
        let at = pos2(plot.x(point.at_millis), plot.y(point.value));
        if steps && let Some(last) = out.last().copied() {
            out.push(pos2(at.x, last.y));
        }
        out.push(at);
    }
    out
}
