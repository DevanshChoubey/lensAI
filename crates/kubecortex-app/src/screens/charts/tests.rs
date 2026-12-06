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
use super::{TickStyle, header_text, note_time, readout, tick_label, tick_labels};
use crate::shell::ClockZone;
use egui::{Rect, pos2};
use kubecortex_api::{ChartHeader, ChartLine, ChartModel, GapKind, GapSpan, Hover, HoverRow};
use kubecortex_core::{MetricPoint, MetricQuery, MetricUnit};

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
        shown: query.shown(),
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
        shown: kubecortex_core::ShownUnit::Millicores,
        dashed: false,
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
        shown: kubecortex_core::ShownUnit::Millicores,
        dashed: false,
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
fn a_gap_is_tagged_with_its_times_and_the_painter_fits_the_tag_to_the_room() {
    let inside = GapSpan {
        from_millis: 250,
        to_millis: 450,
        first_missing_millis: 300,
        last_missing_millis: 400,
        kind: GapKind::Inside,
    };
    assert_eq!(gap_label(&inside, 100, &hm), "no samples t300–t400");
    let before = GapSpan {
        from_millis: 0,
        to_millis: 350,
        first_missing_millis: 0,
        last_missing_millis: 300,
        kind: GapKind::NoDataBefore(kubecortex_api::StartReason::PodStarted),
    };
    // The first sample is one step after the last missing time.
    assert_eq!(gap_label(&before, 100, &hm), "no data before t400");
    let geo = layout(
        &model(MetricQuery::CpuUsage, Vec::new(), vec![before]),
        rect(),
        &hm,
    );
    assert_eq!(
        geo.gaps,
        vec![GapMark {
            rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(35.0, 50.0)),
            label: "no data before t400".to_owned(),
        }]
    );
}

#[test]
fn the_header_names_the_pod_total_or_why_there_is_none() {
    let two = vec![
        ChartLine {
            name: "api".to_owned(),
            runs: Vec::new(),
            shown: kubecortex_core::ShownUnit::Millicores,
            dashed: false,
        },
        ChartLine {
            name: "mesh-proxy".to_owned(),
            runs: Vec::new(),
            shown: kubecortex_core::ShownUnit::Millicores,
            dashed: false,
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

#[test]
fn a_day_shows_on_the_first_tick_and_where_it_changes_only() {
    // provenance: derived. 1_000_000_000_000 ms is 2001-09-09 01:46:40 UTC; ticks 6 h apart
    // from 8 Sep 13:46 cross midnight once, so only the first tick and 9 Sep 01:46 carry a day.
    let hour = 3_600_000;
    let first = 1_000_000_000_000 - 12 * hour;
    let ticks: Vec<i64> = (0..5).map(|k| first + k * 6 * hour).collect();
    assert_eq!(
        tick_labels(&ticks, TickStyle::DayClock, ClockZone::Utc),
        ["8 Sep 13:46", "19:46", "9 Sep 01:46", "07:46", "13:46"]
    );
    assert_eq!(
        tick_labels(&ticks[..1], TickStyle::Clock, ClockZone::Utc),
        ["13:46"]
    );
}

#[test]
fn phase_two_headers_give_each_figure_never_a_sum() {
    let line = |name: &str, shown| ChartLine {
        name: name.to_owned(),
        runs: Vec::new(),
        shown,
        dashed: false,
    };
    // Network: 429056 B/s = 419 KiB/s, 281600 B/s = 275 KiB/s (bare figures).
    let mut m = model(
        MetricQuery::NetRx,
        vec![
            line("rx eth0", kubecortex_core::ShownUnit::KibPerSecond),
            line("tx eth0", kubecortex_core::ShownUnit::KibPerSecond),
        ],
        Vec::new(),
    );
    m.header = ChartHeader::Latest {
        values: vec![429_056, 281_600],
        at_millis: 1000,
    };
    assert_eq!(header_text(&m), "latest rx 419 tx 275");
    // Volume: used 7.25 GiB rounds up to 7.3; capacity 20957446144 B = 19.518 GiB rounds down
    // to 19.5.
    let mut v = model(
        MetricQuery::VolumeUsedBytes,
        vec![
            line("used", kubecortex_core::ShownUnit::GibTenthsUp),
            line("capacity", kubecortex_core::ShownUnit::GibTenthsDown),
        ],
        Vec::new(),
    );
    v.header = ChartHeader::Latest {
        values: vec![7_784_628_224, 20_957_446_144],
        at_millis: 1000,
    };
    assert_eq!(header_text(&v), "latest used 7.3 of 19.5 GiB");
    let mut w = model(MetricQuery::Restarts, Vec::new(), Vec::new());
    w.header = ChartHeader::WorkloadTotal {
        value: 33,
        at_millis: 1000,
    };
    assert_eq!(header_text(&w), "workload total 33");
    w.header = ChartHeader::NoWorkloadTotal;
    assert_eq!(header_text(&w), "no workload total");
}
