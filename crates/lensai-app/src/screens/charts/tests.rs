//! Chart geometry and words (Wave 16 phase 1).
//!
//! provenance: derived. Positions are hand arithmetic on a 100 x 50 plot over a 0..1000 ms window;
//! the rules are the plan's and the mock's (`docs/plans/wave-16.md`, `design/mock/NOTES.md`
//! "Pod detail > Metrics"): gaps are never joined, restarts are steps, a narrow gap is tagged
//! "gap", the header has no pod total when series were not drawn. Times: `1_000_000_000` s after
//! the epoch is 2001-09-09 01:46:40 UTC.

#![expect(
    clippy::float_cmp,
    reason = "test geometry: exact points of hand arithmetic on whole numbers"
)]

use super::geometry::{GapMark, Plot, gap_label, layout};
use super::{TickStyle, header_text, note_time, readout, tick_label};
use crate::shell::ClockZone;
use egui::{Rect, pos2};
use lensai_api::{ChartHeader, ChartLine, ChartModel, GapKind, GapSpan, Hover, HoverRow};
use lensai_core::{MetricPoint, MetricQuery, MetricUnit};

fn rect() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0))
}

fn point(at_millis: i64, value: i64) -> MetricPoint {
    MetricPoint { at_millis, value }
}

fn model(query: MetricQuery, lines: Vec<ChartLine>, gaps: Vec<GapSpan>) -> ChartModel {
    ChartModel {
        query,
        unit: query.unit(),
        start_millis: 0,
        end_millis: 1000,
        step_millis: 100,
        lines,
        gaps,
        y_max: 10,
        y_ticks: vec![0, 5, 10],
        x_ticks: vec![0, 200, 500, 700, 1000],
        header: ChartHeader::NoSamples,
        hidden: Vec::new(),
        steps: matches!(query, MetricQuery::Restarts),
        sampled_at_millis: None,
        points: 11,
        notes: Vec::new(),
    }
}

fn hm(millis: i64) -> String {
    format!("t{millis}")
}

#[test]
fn times_and_values_map_onto_the_plot_and_are_clamped() {
    let plot = Plot {
        rect: rect(),
        start_millis: 0,
        end_millis: 1000,
        y_max: 10,
    };
    assert_eq!(plot.x(500), 50.0);
    assert_eq!(plot.x(-5), 0.0);
    assert_eq!(plot.x(2000), 100.0);
    assert_eq!(plot.y(0), 50.0);
    assert_eq!(plot.y(5), 25.0);
    assert_eq!(plot.y(10), 0.0);
    assert_eq!(plot.y(99), 0.0);
    assert_eq!(plot.time_at(50.0), 500);
    assert_eq!(plot.time_at(-20.0), 0);
}

#[test]
fn two_runs_are_never_joined_across_a_gap() {
    let line = ChartLine {
        name: "api".to_owned(),
        runs: vec![
            vec![point(0, 2), point(100, 3), point(200, 4)],
            vec![point(500, 4), point(600, 5)],
        ],
    };
    let gap = GapSpan {
        from_millis: 250,
        to_millis: 450,
        first_missing_millis: 300,
        last_missing_millis: 400,
        kind: GapKind::Inside,
    };
    let geo = layout(
        &model(MetricQuery::CpuUsage, vec![line], vec![gap]),
        rect(),
        &hm,
    );
    let runs = geo.lines.first().expect("one line");
    assert_eq!(runs.len(), 2, "two polylines, not one");
    let mark = geo.gaps.first().expect("one gap");
    assert_eq!(mark.rect.left(), 25.0);
    assert_eq!(mark.rect.right(), 45.0);
    let first_right = runs[0].iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let second_left = runs[1].iter().map(|p| p.x).fold(f32::MAX, f32::min);
    assert!(first_right <= mark.rect.left());
    assert!(second_left >= mark.rect.right());
    assert_eq!(
        runs[0],
        vec![pos2(0.0, 40.0), pos2(10.0, 35.0), pos2(20.0, 30.0)]
    );
}

#[test]
fn restarts_are_drawn_as_steps_across_then_up() {
    let line = ChartLine {
        name: "gateway".to_owned(),
        runs: vec![vec![point(0, 1), point(100, 1), point(200, 2)]],
    };
    let geo = layout(
        &model(MetricQuery::Restarts, vec![line], Vec::new()),
        rect(),
        &hm,
    );
    let run = &geo.lines[0][0];
    // y(1) = 45, y(2) = 40.
    assert_eq!(
        run,
        &vec![
            pos2(0.0, 45.0),
            pos2(10.0, 45.0),
            pos2(10.0, 45.0),
            pos2(20.0, 45.0),
            pos2(20.0, 40.0),
        ]
    );
    for pair in run.windows(2) {
        assert!(
            pair[0].x == pair[1].x || pair[0].y == pair[1].y,
            "a step segment is across or up, never sloped: {pair:?}"
        );
    }
}

#[test]
fn a_narrow_gap_is_tagged_gap_and_a_wide_one_names_its_times() {
    let inside = GapSpan {
        from_millis: 250,
        to_millis: 450,
        first_missing_millis: 300,
        last_missing_millis: 400,
        kind: GapKind::Inside,
    };
    assert_eq!(gap_label(&inside, 100, 50.0, &hm), "gap");
    assert_eq!(gap_label(&inside, 100, 51.0, &hm), "no samples t300–t400");
    let before = GapSpan {
        from_millis: 0,
        to_millis: 350,
        first_missing_millis: 0,
        last_missing_millis: 300,
        kind: GapKind::NoDataBefore(lensai_api::StartReason::PodStarted),
    };
    // The first sample is one step after the last missing time.
    assert_eq!(gap_label(&before, 100, 200.0, &hm), "no data before t400");
    let geo = layout(
        &model(MetricQuery::CpuUsage, Vec::new(), vec![before]),
        rect(),
        &hm,
    );
    assert_eq!(
        geo.gaps,
        vec![GapMark {
            rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(35.0, 50.0)),
            label: "gap".to_owned(),
        }]
    );
}

#[test]
fn the_header_names_the_pod_total_or_why_there_is_none() {
    let two = vec![
        ChartLine {
            name: "api".to_owned(),
            runs: Vec::new(),
        },
        ChartLine {
            name: "mesh-proxy".to_owned(),
            runs: Vec::new(),
        },
    ];
    let mut m = model(MetricQuery::CpuUsage, two, Vec::new());
    m.header = ChartHeader::PodTotal {
        value: 205,
        at_millis: 1000,
    };
    assert_eq!(header_text(&m), "pod, latest 205m");
    m.lines.truncate(1);
    assert_eq!(header_text(&m), "latest 205m");
    m.header = ChartHeader::NoPodTotal { hidden: 2 };
    assert_eq!(header_text(&m), "no pod total: 2 series not drawn");
    m.header = ChartHeader::NoSamples;
    assert_eq!(header_text(&m), "no samples");
}

#[test]
fn the_read_out_gives_each_series_or_no_sample_never_a_guess() {
    let m = model(MetricQuery::Restarts, Vec::new(), Vec::new());
    assert_eq!(m.unit, MetricUnit::Count);
    let hover = Hover {
        at_millis: 1_000_000_000_000,
        rows: vec![
            HoverRow {
                name: "gateway".to_owned(),
                value: Some(17),
            },
            HoverRow {
                name: "sidecar".to_owned(),
                value: None,
            },
        ],
    };
    assert_eq!(
        readout(&m, &hover, TickStyle::Clock, ClockZone::Utc),
        vec!["01:46:40", "gateway 17", "sidecar no sample"]
    );
    assert_eq!(
        readout(&m, &hover, TickStyle::Day, ClockZone::Utc)[0],
        "9 Sep 01:46:40"
    );
}

#[test]
fn time_ticks_follow_the_range() {
    let at = 1_000_000_000_000;
    assert_eq!(tick_label(at, TickStyle::Clock, ClockZone::Utc), "01:46");
    assert_eq!(
        tick_label(at, TickStyle::DayClock, ClockZone::Utc),
        "9 Sep 01:46"
    );
    assert_eq!(tick_label(at, TickStyle::Day, ClockZone::Utc), "9 Sep");
}

#[test]
fn notes_name_the_day_on_the_long_ranges() {
    let at = 1_000_000_000_000;
    assert_eq!(note_time(at, TickStyle::Clock, ClockZone::Utc), "01:46");
    assert_eq!(
        note_time(at, TickStyle::DayClock, ClockZone::Utc),
        "9 Sep 01:46"
    );
    assert_eq!(note_time(at, TickStyle::Day, ClockZone::Utc), "9 Sep 01:46");
}
