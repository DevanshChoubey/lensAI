//! A chart card in a narrow column: its time-axis labels never overlap, and its legend and the
//! card itself stay inside the column.
//!
//! provenance: derived from `design/mock/index.html`. `.mgrid` is
//! `repeat(auto-fit,minmax(300px,1fr))` and `.mchart{min-width:0; padding:10px 12px 8px}`, so a
//! card is never wider than its column and its content box is the column less 12 points each side.
//! `.mleg{display:flex; flex-wrap:wrap}` wraps the legend inside that box. The mock's time ticks
//! (`w16Chart`, five labels at `k*(n-1)/4`, first start-anchored, last end-anchored) are drawn in an
//! SVG that scales with the card, so no two labels ever touch; the app draws at fixed text size, so
//! it must drop a middle label rather than paint it over its neighbour.

use super::{ChartBody, ChartSpec, TickStyle, chart};
use crate::shell::ClockZone;
use crate::skeleton;
use crate::theme::Theme;
use egui::{Context, Pos2, RawInput, Rect, Shape, vec2};
use kubecortex_api::{ChartHeader, ChartLine, ChartModel};
use kubecortex_core::{MetricPoint, MetricQuery, ShownUnit};
use std::time::UNIX_EPOCH;

const HOUR: i64 = 3_600_000;

fn model() -> ChartModel {
    let query = MetricQuery::MemoryWorkingSet;
    let line = |name: &str| ChartLine {
        name: name.to_owned(),
        runs: vec![
            (0..=4)
                .map(|k| MetricPoint {
                    at_millis: k * HOUR / 4,
                    value: k * 100 * 1024 * 1024,
                })
                .collect(),
        ],
        shown: ShownUnit::MibUp,
        dashed: false,
    };
    ChartModel {
        query,
        unit: query.unit(),
        shown: ShownUnit::MibUp,
        start_millis: 0,
        end_millis: HOUR,
        step_millis: HOUR / 4,
        lines: vec![
            line("checkout-api-7d9f8c6b5-2xkqp"),
            line("checkout-api-7d9f8c6b5-9wq4m"),
            line("checkout-api-7d9f8c6b5-k7c2n"),
        ],
        gaps: Vec::new(),
        y_max: 400 * 1024 * 1024,
        y_ticks: vec![0, 200 * 1024 * 1024, 400 * 1024 * 1024],
        x_ticks: (0..5).map(|k| k * HOUR / 4).collect(),
        header: ChartHeader::WorkloadTotal {
            value: 400 * 1024 * 1024,
            at_millis: HOUR,
        },
        hidden: Vec::new(),
        steps: false,
        sampled_at_millis: None,
        points: 5,
        notes: Vec::new(),
    }
}

/// Every painted text with its rectangle, and the rectangle the card took, at `width` points.
fn render(width: f32) -> (Vec<(String, Rect)>, Rect) {
    let theme = Theme::light();
    let spec = ChartSpec {
        title: "Memory",
        unit_note: "MiB, working set",
        source: String::new(),
        notes: Vec::new(),
        range_label: "1 h",
        ticks: TickStyle::Clock,
        zone: ClockZone::Utc,
    };
    let m = model();
    let ctx = Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0))),
        ..RawInput::default()
    };
    crate::theme::install(&ctx);
    ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
    let mut found = Vec::new();
    let mut taken = Rect::NOTHING;
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            skeleton::begin_frame(ui.ctx(), UNIX_EPOCH, true);
            ui.set_max_width(width);
            chart(ui, &theme, &spec, &ChartBody::Model(&m));
            taken = ui.min_rect();
        });
        output.textures_delta.clear();
        found.clear();
        let mut stack: Vec<Shape> = output.shapes.iter().map(|c| c.shape.clone()).collect();
        while let Some(shape) = stack.pop() {
            match shape {
                Shape::Vec(inner) => stack.extend(inner),
                Shape::Text(t) => {
                    let rect = t.galley.rect.translate(t.pos.to_vec2());
                    found.push((t.galley.text().to_owned(), rect));
                }
                Shape::Noop
                | Shape::Circle(_)
                | Shape::Ellipse(_)
                | Shape::LineSegment { .. }
                | Shape::Path(_)
                | Shape::Rect(_)
                | Shape::Mesh(_)
                | Shape::QuadraticBezier(_)
                | Shape::CubicBezier(_)
                | Shape::Callback(_) => {}
            }
        }
    }
    (found, taken)
}

#[test]
fn time_labels_never_overlap_at_any_card_width() {
    // 230 is a third of a pane in the side-pane layout, 300 the mock's minimum column.
    for width in [230.0, 260.0, 300.0, 380.0, 640.0] {
        let (texts, _) = render(width);
        let mut labels: Vec<&(String, Rect)> = texts
            .iter()
            .filter(|(t, _)| t.len() == 5 && t.as_bytes().get(2) == Some(&b':'))
            .collect();
        assert!(labels.len() >= 2, "{width}: {labels:?}");
        labels.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        for pair in labels.windows(2) {
            assert!(
                pair[0].1.right() < pair[1].1.left(),
                "{width}: {:?} overlaps {:?}",
                pair[0],
                pair[1]
            );
        }
        // The first and the last label are always kept (the mock's start and end anchors).
        assert_eq!(
            labels.first().map(|l| l.0.as_str()),
            Some("00:00"),
            "{width}"
        );
        assert_eq!(
            labels.last().map(|l| l.0.as_str()),
            Some("01:00"),
            "{width}"
        );
    }
}

#[test]
fn the_card_and_its_legend_stay_inside_the_column() {
    for width in [230.0, 260.0, 300.0, 380.0] {
        let (texts, taken) = render(width);
        assert!(taken.right() <= width + 0.5, "{width}: card {taken:?}");
        for (text, rect) in &texts {
            assert!(
                rect.right() <= width - 12.0 + 0.5,
                "{width}: {text:?} leaves the card's content box: {rect:?}"
            );
        }
        // Every line is still named (truncated at most), none dropped.
        for name in ["2xkqp", "9wq4m", "k7c2n"] {
            let shown = texts.iter().any(|(t, _)| {
                t.contains("checkout-api") && {
                    t.ends_with(name) || t.contains('…') || t.contains("...")
                }
            });
            assert!(shown, "{width}: legend entry {name} missing: {texts:?}");
        }
    }
}
