//! A chart in its loading state (Wave 18, `docs/plans/wave-18.md`; `design/mock/NOTES.md`
//! "Wave 18: loading", the chart rows, shots 10 and 11): the real title and unit, the axis frame
//! and a faint shimmer area in the plot, never a line and never a value on the axis.
//!
//! provenance: derived. The expected words are the mock's: title and unit as the chart is
//! titled, the line "asking Prometheus · step 15 s", and the time labels worked by hand: a window
//! of 0 to 3 600 000 ms is 00:00 to 01:00 UTC, and the five ticks fall every quarter of it, so
//! 00:00, 00:15, 00:30, 00:45 and 01:00. The pulse is the mock's `--skop`: opaque 0.94 at 0 s of
//! its 2.8 s cycle and 0.54 at 1.4 s (`0.74 + 0.2 cos`).

use super::{ChartBody, ChartSpec, TickStyle, chart, colours};
use crate::shell::ClockZone;
use crate::skeleton;
use crate::theme::Theme;
use egui::epaint::ColorMode;
use egui::{Color32, Context, Pos2, RawInput, Rect, Shape, vec2};
use std::time::{Duration, UNIX_EPOCH};

fn spec() -> ChartSpec<'static> {
    ChartSpec {
        title: "CPU",
        unit_note: "millicores",
        source: "asking Prometheus \u{b7} step 15 s".to_owned(),
        notes: Vec::new(),
        range_label: "1 h",
        ticks: TickStyle::Clock,
        zone: ClockZone::Utc,
    }
}

fn flatten(shape: &Shape, out: &mut Vec<Shape>) {
    if let Shape::Vec(inner) = shape {
        for each in inner {
            flatten(each, out);
        }
    } else {
        out.push(shape.clone());
    }
}

/// Every shape one frame of a loading chart paints, `at_ms` milliseconds after the epoch.
fn loading_shapes(reduced: bool, at_ms: u64) -> Vec<Shape> {
    let ctx = Context::default();
    let theme = Theme::light();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 400.0))),
        ..RawInput::default()
    };
    // The app's fonts apply from the next frame: install them, and let one frame pass.
    crate::theme::install(&ctx);
    ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            skeleton::begin_frame(ui.ctx(), UNIX_EPOCH + Duration::from_millis(at_ms), reduced);
            chart(
                ui,
                &theme,
                &spec(),
                &ChartBody::Loading {
                    start_millis: 0,
                    end_millis: 3_600_000,
                },
            );
        });
        output.textures_delta.clear();
        shapes.clear();
        for clipped in &output.shapes {
            flatten(&clipped.shape, &mut shapes);
        }
    }
    shapes
}

fn texts(shapes: &[Shape]) -> Vec<String> {
    let mut words: Vec<String> = shapes
        .iter()
        .filter_map(|s| {
            if let Shape::Text(t) = s {
                Some(t.galley.text().to_owned())
            } else {
                None
            }
        })
        .collect();
    words.sort();
    words
}

/// The faint filled rectangles wide and tall enough to be the plot's area (the card's own fill
/// is solid, so it is not one).
fn plot_areas(shapes: &[Shape]) -> Vec<(Rect, Color32)> {
    shapes
        .iter()
        .filter_map(|s| {
            if let Shape::Rect(r) = s
                && (1..128).contains(&r.fill.a())
                && r.rect.width() > 200.0
                && r.rect.height() > 120.0
            {
                Some((r.rect, r.fill))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_loading_chart_shows_title_unit_and_the_time_frame_and_nothing_that_looks_like_data() {
    let shapes = loading_shapes(false, 0);
    // Exactly these words: the title, the unit, the asking line and the five time ticks. A value
    // tick ("1000m") or the old "Reading from Prometheus..." in the plot would be another.
    let mut expected: Vec<String> = [
        "CPU",
        "millicores",
        "asking Prometheus \u{b7} step 15 s",
        "00:00",
        "00:15",
        "00:30",
        "00:45",
        "01:00",
    ]
    .map(str::to_owned)
    .to_vec();
    expected.sort();
    assert_eq!(texts(&shapes), expected);
}

#[test]
fn a_loading_chart_strokes_the_frame_and_no_series_line() {
    let theme = Theme::light();
    let series = colours(&theme);
    let frame = [theme.palette.line, theme.palette.line_2];
    let mut axis_segments = 0;
    for shape in loading_shapes(false, 0) {
        let colour = if let Shape::LineSegment { stroke, .. } = &shape {
            Some(stroke.color)
        } else if let Shape::Path(path) = &shape
            && let ColorMode::Solid(c) = path.stroke.color
        {
            Some(c)
        } else {
            None
        };
        if let Some(colour) = colour {
            assert!(!series.contains(&colour), "a series colour was stroked");
            assert!(
                frame.contains(&colour),
                "only the frame (grid and axes) is stroked, not {colour:?}"
            );
            if colour == theme.palette.line_2 {
                axis_segments += 1;
            }
        }
    }
    // Two axis lines and one tick under each of the five times.
    assert!(
        axis_segments >= 7,
        "the axis frame is drawn: {axis_segments}"
    );
}

#[test]
fn a_loading_chart_has_a_faint_shimmer_area_in_the_plot() {
    let shapes = loading_shapes(false, 0);
    let areas = plot_areas(&shapes);
    assert_eq!(areas.len(), 1, "one area fills the plot");
    let (rect, fill) = areas[0];
    // The plot is inset from the card on the left (value labels) and the bottom (time labels).
    assert!(rect.width() > 250.0 && rect.height() > 150.0, "{rect:?}");
    assert!((1..128).contains(&fill.a()), "faint, not solid: {fill:?}");
}

#[test]
fn reduce_motion_pulses_the_area_and_draws_no_crest() {
    let at_zero = loading_shapes(true, 0);
    let at_trough = loading_shapes(true, 1400);
    let alpha = |shapes: &[Shape]| plot_areas(shapes).first().map(|(_, c)| c.a());
    let (high, low) = (alpha(&at_zero), alpha(&at_trough));
    assert!(high.is_some() && low.is_some(), "the area is drawn");
    assert!(
        high > low,
        "opaque at the top of the pulse, dim at the bottom: {high:?} {low:?}"
    );
    assert!(
        !at_zero
            .iter()
            .chain(&at_trough)
            .any(|s| matches!(s, Shape::Mesh(_))),
        "no sweeping crest in the pulse"
    );
}

#[test]
fn full_motion_does_not_pulse_the_area() {
    let alpha = |shapes: &[Shape]| plot_areas(shapes).first().map(|(_, c)| c.a());
    let (a, b) = (
        alpha(&loading_shapes(false, 0)),
        alpha(&loading_shapes(false, 1400)),
    );
    assert!(a.is_some(), "the area is drawn");
    assert_eq!(a, b);
}
