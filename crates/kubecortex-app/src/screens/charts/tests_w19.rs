//! Wave 19, U4, U16 and U27 on the charts: the categorical series palette, dashed series with
//! matching legend swatches, ticks at 11 points whatever the width, Memory ticks without the
//! unit, and gap tags that shorten then hide.
//!
//! provenance: derived from `design/mock/NOTES.md` "Wave 19: UX review" rows U4, U16, U27 and
//! the mock's block "Wave 19 (2026-12-01): UX review" (`--c19-0..7`, `W19_COL`, `w19ScreenText`).
//! The colours are the mock's hex values; widths are hand arithmetic in points.

use super::geometry::{SHORT_GAP, fit_gap_label};
use super::{ChartBody, ChartSpec, TICK_FONT, TickStyle, chart, colour, is_dashed, tick_text};
use crate::shell::ClockZone;
use crate::skeleton;
use crate::theme::Theme;
use egui::{Color32, Context, Pos2, RawInput, Rect, Shape, vec2};
use kubecortex_api::{ChartHeader, ChartLine, ChartModel};
use kubecortex_core::{MetricPoint, MetricQuery, ShownUnit};
use std::time::UNIX_EPOCH;

/// The palette's series colours, light and dark (the one definition, in `theme.rs`).
const SERIES_LIGHT: [Color32; 8] = Theme::light().palette.series();
const SERIES_DARK: [Color32; 8] = Theme::dark().palette.series();

fn line(name: &str, dashed: bool) -> ChartLine {
    ChartLine {
        name: name.to_owned(),
        runs: vec![
            (0..=10)
                .map(|k| MetricPoint {
                    at_millis: k * 100,
                    value: k * 100 * 1024 * 1024,
                })
                .collect(),
        ],
        shown: ShownUnit::MibUp,
        dashed,
    }
}

fn model(lines: Vec<ChartLine>) -> ChartModel {
    let query = MetricQuery::MemoryWorkingSet;
    ChartModel {
        query,
        unit: query.unit(),
        shown: ShownUnit::MibUp,
        start_millis: 0,
        end_millis: 1000,
        step_millis: 100,
        lines,
        gaps: Vec::new(),
        y_max: 1000 * 1024 * 1024,
        y_ticks: vec![0, 500 * 1024 * 1024, 1000 * 1024 * 1024],
        x_ticks: vec![0, 500, 1000],
        header: ChartHeader::NoSamples,
        hidden: Vec::new(),
        steps: false,
        sampled_at_millis: None,
        points: 11,
        notes: Vec::new(),
    }
}

fn spec(title: &'static str) -> ChartSpec<'static> {
    ChartSpec {
        title,
        unit_note: "MiB, working set",
        source: String::new(),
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

/// Every shape one frame of `model` paints in a card `width` points wide.
fn shapes_of(model: &ChartModel, title: &'static str, width: f32, theme: &Theme) -> Vec<Shape> {
    let ctx = Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.0))),
        ..RawInput::default()
    };
    crate::theme::install(&ctx);
    ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            skeleton::begin_frame(ui.ctx(), UNIX_EPOCH, true);
            chart(ui, theme, &spec(title), &ChartBody::Model(model));
        });
        output.textures_delta.clear();
        shapes.clear();
        for clipped in &output.shapes {
            flatten(&clipped.shape, &mut shapes);
        }
    }
    shapes
}

#[test]
fn series_colours_are_the_mocks_categorical_palette_with_no_red_or_pink() {
    // The mock's `--c19-0..7`, light and dark, as hex.
    let light = [
        0x0025_63A6,
        0x000F_7A6E,
        0x006B_4FC8,
        0x006E_7A1F,
        0x0056_636F,
        0x008A_5A00,
        0x002F_7FA8,
        0x007A_6A55,
    ];
    let dark = [
        0x007D_B2EC,
        0x004F_C1B0,
        0x00A9_94F0,
        0x00B5_C060,
        0x009A_A8B8,
        0x00D9_A54A,
        0x006C_C4E8,
        0x00C2_B39C,
    ];
    let hex = |c: Color32| u32::from_be_bytes([0, c.r(), c.g(), c.b()]);
    assert_eq!(Theme::light().palette.series().map(hex), light);
    assert_eq!(Theme::dark().palette.series().map(hex), dark);
    // None leans red or pink: red does not exceed both green and blue by much, and a pink has
    // blue above green with red highest. The seven non-brown entries all have blue or green on top.
    for c in SERIES_LIGHT.iter().chain(&SERIES_DARK) {
        let red_led =
            u16::from(c.r()) > 2 * u16::from(c.g()) && u16::from(c.r()) > 2 * u16::from(c.b());
        assert!(!red_led, "{c:?} reads as red");
    }
    // The ninth series wraps to the first.
    assert_eq!(colour(&Theme::light(), 8), colour(&Theme::light(), 0));
}

#[test]
fn series_are_dashed_in_turn_and_a_model_asked_dashed_stays_dashed() {
    let m = model(vec![
        line("api", false),
        line("mesh-proxy", false),
        line("c", false),
    ]);
    assert!(!is_dashed(&m, 0));
    assert!(is_dashed(&m, 1));
    assert!(!is_dashed(&m, 2));
    let capacity = model(vec![line("used", false), line("capacity", true)]);
    assert!(is_dashed(&capacity, 1));
    let first_dashed = model(vec![line("capacity", true)]);
    assert!(is_dashed(&first_dashed, 0));
}

#[test]
fn the_legend_swatch_of_a_dashed_series_is_dashed_and_the_solid_one_is_a_square() {
    let theme = Theme::light();
    let m = model(vec![line("api", false), line("mesh-proxy", false)]);
    let shapes = shapes_of(&m, "CPU", 480.0, &theme);
    // The solid swatch is an 8 x 8 filled square in series colour 0; the dashed one is a dashed
    // line of series colour 1 (not a filled square).
    let square = shapes.iter().any(|s| {
        matches!(s, Shape::Rect(r) if r.fill == SERIES_LIGHT[0]
            && (r.rect.width() - 8.0).abs() < 0.01 && (r.rect.height() - 8.0).abs() < 0.01)
    });
    assert!(square, "api's swatch is a solid square");
    let filled_1 = shapes
        .iter()
        .any(|s| matches!(s, Shape::Rect(r) if r.fill == SERIES_LIGHT[1]));
    assert!(!filled_1, "mesh-proxy's swatch is not a filled square");
    let dashed_1 = shapes.iter().any(|s| {
        matches!(s, Shape::Path(p)
            if matches!(p.stroke.color, egui::epaint::ColorMode::Solid(c) if c == SERIES_LIGHT[1]))
            || matches!(s, Shape::LineSegment { stroke, .. } if stroke.color == SERIES_LIGHT[1])
    });
    assert!(
        dashed_1,
        "mesh-proxy's swatch and line are drawn in series colour 1"
    );
}

#[test]
fn ticks_are_eleven_points_at_any_chart_width() {
    assert!((TICK_FONT - 11.0).abs() < f32::EPSILON);
    let theme = Theme::light();
    let m = model(vec![line("api", false)]);
    for width in [320.0, 480.0, 900.0] {
        let shapes = shapes_of(&m, "Memory", width, &theme);
        let mut sizes = Vec::new();
        for s in &shapes {
            if let Shape::Text(t) = s {
                let text = t.galley.text();
                // Value ticks ("500", "1000") and time ticks ("00:00").
                if text == "500" || text == "00:00" {
                    sizes.push(t.galley.job.sections[0].format.font_id.size);
                }
            }
        }
        assert!(!sizes.is_empty(), "ticks drawn at {width}");
        assert!(
            sizes.iter().all(|s| (s - 11.0).abs() < 0.01),
            "{width}: {sizes:?}"
        );
    }
}

#[test]
fn memory_ticks_drop_the_unit_and_the_others_keep_it() {
    let m = model(vec![line("api", false)]);
    let mib = 1024 * 1024;
    // 1000 MiB is the unit-less "1000" on Memory, "1000 MiB" elsewhere.
    assert_eq!(tick_text(&m, &spec("Memory"), 1000 * mib), "1000");
    assert_eq!(tick_text(&m, &spec("Memory available"), 1000 * mib), "1000");
    assert_eq!(tick_text(&m, &spec("CPU"), 1000 * mib), "1000 MiB");
    // Painted: the axis of a Memory chart has "500" and no "500 MiB".
    let theme = Theme::light();
    let words: Vec<String> = shapes_of(&m, "Memory", 480.0, &theme)
        .iter()
        .filter_map(|s| {
            if let Shape::Text(t) = s {
                Some(t.galley.text().to_owned())
            } else {
                None
            }
        })
        .collect();
    assert!(words.contains(&"500".to_owned()), "{words:?}");
    assert!(!words.contains(&"500 MiB".to_owned()), "{words:?}");
}

#[test]
fn a_gap_tag_shortens_to_no_data_then_hides() {
    // Hand widths: 6 points a character.
    let width_of = |text: &str| text.chars().map(|_| 6.0_f32).sum::<f32>();
    let full = "no samples 13:21\u{2013}13:27";
    // 22 characters: 132 points.
    assert_eq!(fit_gap_label(full, 132.0, &width_of).as_deref(), Some(full));
    // Too narrow for the full tag, wide enough for "no data" (7 characters, 42 points).
    assert_eq!(
        fit_gap_label(full, 131.9, &width_of).as_deref(),
        Some(SHORT_GAP)
    );
    assert_eq!(
        fit_gap_label(full, 42.0, &width_of).as_deref(),
        Some("no data")
    );
    // Too narrow even for that: no tag at all, never a cut one.
    assert_eq!(fit_gap_label(full, 41.9, &width_of), None);
    assert_eq!(fit_gap_label(full, -3.0, &width_of), None);
}
