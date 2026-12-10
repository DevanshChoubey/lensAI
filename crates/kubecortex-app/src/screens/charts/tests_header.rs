//! The chart card's header row: the title, the unit note and the header figure never overlap and
//! stay inside the card, at the width of the Metrics pane and at a narrow one.
//!
//! provenance: derived from `design/mock/index.html` `.mch` (`display:flex; gap:8px;
//! white-space:nowrap`) with `.mchart{min-width:0; padding:10px 12px 8px}`: the three pieces sit
//! in one row in the order title, unit note, figure, with a positive gap, and the card's content
//! box is the card width less the 12 point padding each side. The mock never lets one piece paint
//! over another; where the row cannot fit, the app puts the figure on its own line below.

use super::{ChartBody, ChartSpec, TickStyle, chart};
use crate::shell::ClockZone;
use crate::skeleton;
use crate::theme::Theme;
use egui::{Context, Pos2, RawInput, Rect, Shape, vec2};
use kubecortex_api::{ChartHeader, ChartLine, ChartModel};
use kubecortex_core::{MetricPoint, MetricQuery, ShownUnit};
use std::time::UNIX_EPOCH;

fn model(header: ChartHeader, lines: usize) -> ChartModel {
    let query = MetricQuery::MemoryWorkingSet;
    let line = |name: &str| ChartLine {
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
        dashed: false,
    };
    ChartModel {
        query,
        unit: query.unit(),
        shown: ShownUnit::MibUp,
        start_millis: 0,
        end_millis: 1000,
        step_millis: 100,
        lines: (0..lines).map(|k| line(&format!("pod-{k}"))).collect(),
        gaps: Vec::new(),
        y_max: 1000 * 1024 * 1024,
        y_ticks: vec![0, 500 * 1024 * 1024, 1000 * 1024 * 1024],
        x_ticks: vec![0, 500, 1000],
        header,
        hidden: Vec::new(),
        steps: false,
        sampled_at_millis: None,
        points: 11,
        notes: Vec::new(),
    }
}

/// The painted rectangles of the header's three texts in a card `width` points wide.
fn header_rects(model: &ChartModel, width: f32) -> (Vec<(String, Rect)>, Rect) {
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
    let ctx = Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.0))),
        ..RawInput::default()
    };
    crate::theme::install(&ctx);
    ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
    let mut found = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            skeleton::begin_frame(ui.ctx(), UNIX_EPOCH, true);
            chart(ui, &theme, &spec, &ChartBody::Model(model));
        });
        output.textures_delta.clear();
        found.clear();
        let mut stack: Vec<Shape> = output.shapes.iter().map(|c| c.shape.clone()).collect();
        while let Some(shape) = stack.pop() {
            match shape {
                Shape::Vec(inner) => stack.extend(inner),
                Shape::Text(t) => {
                    let text = t.galley.text().to_owned();
                    let rect = t.galley.rect.translate(t.pos.to_vec2());
                    found.push((text, rect));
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
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 500.0));
    let words = ["Memory", "MiB, working set"];
    let header = found
        .into_iter()
        .filter(|(t, _)| {
            words.contains(&t.as_str()) || t.starts_with("latest") || t.contains("total")
        })
        .collect();
    (header, screen)
}

#[test]
fn header_pieces_never_overlap_and_stay_inside_the_card() {
    let figures = [
        model(
            ChartHeader::Latest {
                values: vec![7 * 1024 * 1024 * 1024, 19 * 1024 * 1024 * 1024],
                at_millis: 1000,
            },
            2,
        ),
        model(
            ChartHeader::WorkloadTotal {
                value: 1000 * 1024 * 1024,
                at_millis: 1000,
            },
            3,
        ),
    ];
    for m in &figures {
        // 380 is about the Metrics pane's card, 300 the mock's `.mgrid` minimum column, 240 narrower.
        for width in [240.0, 300.0, 380.0, 640.0] {
            let (pieces, _) = header_rects(m, width);
            assert_eq!(pieces.len(), 3, "{width}: {pieces:?}");
            for (i, (a, ra)) in pieces.iter().enumerate() {
                assert!(
                    ra.right() <= width - 12.0 + 0.5,
                    "{width}: {a:?} leaves the card: {ra:?}"
                );
                for (b, rb) in pieces.iter().skip(i + 1) {
                    assert!(
                        !ra.intersects(*rb),
                        "{width}: {a:?} {ra:?} overlaps {b:?} {rb:?}"
                    );
                }
            }
        }
    }
}
