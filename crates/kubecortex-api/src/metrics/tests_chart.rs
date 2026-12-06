//! Chart geometry and gap logic (Wave 16 phase 1). Every expected value is derived by hand in
//! the test from the inputs written next to it; none is copied from the engine's output.

use std::collections::BTreeMap;

use kubecortex_core::{MetricGap, MetricPoint, MetricQuery, MetricSeries, MetricUnit};

use super::chart::{ChartHeader, GapKind, GapSpan, HoverRow, RangeReply, StartReason, build_chart};
use super::convert::MetricAnswer;

/// Window: 1000 s to 1600 s at 60 s steps, so 11 sample times `1_000_000` ms .. `1_600_000` ms.
const START: u64 = 1000;
const END: u64 = 1600;
const STEP: u64 = 60;

fn t(i: i64) -> i64 {
    1_000_000 + i * 60_000
}

fn series(container: &str, unit: MetricUnit, points: &[(i64, i64)]) -> MetricSeries {
    MetricSeries {
        labels: BTreeMap::from([("container".to_owned(), container.to_owned())]),
        unit,
        points: points
            .iter()
            .map(|&(i, value)| MetricPoint {
                at_millis: t(i),
                value,
            })
            .collect(),
    }
}

fn reply(series: Vec<MetricSeries>, dropped: &[&str], gaps: Vec<MetricGap>) -> RangeReply {
    RangeReply {
        start_seconds: START,
        end_seconds: END,
        step_seconds: STEP,
        answer: MetricAnswer { series, gaps },
        dropped: dropped
            .iter()
            .map(|c| BTreeMap::from([("container".to_owned(), (*c).to_owned())]))
            .collect(),
        forwarded: None,
    }
}

#[test]
fn the_grid_spans_start_to_end_inclusive_with_five_time_ticks() {
    // Derived: (1600 - 1000) / 60 = 10 steps, so 11 sample times. Ticks at indexes
    // 0, 10/4=2, 20/4=5, 30/4=7, 40/4=10 (integer division).
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(0, 5)])],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(chart.points, 11);
    assert_eq!(chart.start_millis, 1_000_000);
    assert_eq!(chart.end_millis, 1_600_000);
    assert_eq!(chart.step_millis, 60_000);
    assert_eq!(chart.x_ticks, vec![t(0), t(2), t(5), t(7), t(10)]);
}

#[test]
fn a_missing_sample_splits_the_line_and_is_never_joined() {
    // Samples at 0..=3 and 6..=10: 4 and 5 are missing, so two runs of 4 and 5 points.
    let points: Vec<(i64, i64)> = (0..=3).chain(6..=10).map(|i| (i, 100)).collect();
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &points)],
            &[],
            vec![],
        ),
        None,
    );
    let runs: Vec<usize> = chart.lines[0].runs.iter().map(Vec::len).collect();
    assert_eq!(runs, vec![4, 5]);
    // The hatched span runs from half a step after the last sample (t(3) + 30 s) to half a
    // step before the next (t(6) - 30 s).
    assert_eq!(
        chart.gaps,
        vec![GapSpan {
            from_millis: t(3) + 30_000,
            to_millis: t(6) - 30_000,
            first_missing_millis: t(4),
            last_missing_millis: t(5),
            kind: GapKind::Inside,
        }]
    );
}

#[test]
fn a_time_is_a_gap_only_when_no_drawn_series_has_a_sample() {
    // "api" misses 4, "sidecar" has it: no gap at 4. Both miss 8: a gap at 8 only.
    let api: Vec<(i64, i64)> = (0..=10)
        .filter(|i| *i != 4 && *i != 8)
        .map(|i| (i, 1))
        .collect();
    let side: Vec<(i64, i64)> = (0..=10).filter(|i| *i != 8).map(|i| (i, 1)).collect();
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![
                series("api", MetricUnit::Millicores, &api),
                series("sidecar", MetricUnit::Millicores, &side),
            ],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(chart.gaps.len(), 1);
    assert_eq!(chart.gaps[0].first_missing_millis, t(8));
    assert_eq!(chart.gaps[0].last_missing_millis, t(8));
    // "api" still splits at 4: its own line is never joined over its own missing sample.
    assert_eq!(chart.lines[0].runs.len(), 3);
}

#[test]
fn the_leading_run_names_the_pod_start_when_the_pod_started_inside_the_window() {
    // First sample at index 3. The pod was created at t(2) + 10 s, after the first sample
    // time t(0): "the pod started then".
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(3, 1), (4, 1)])],
            &[],
            vec![],
        ),
        Some(t(2) + 10_000),
    );
    assert_eq!(
        chart.gaps[0],
        GapSpan {
            from_millis: t(0),
            to_millis: t(2) + 30_000,
            first_missing_millis: t(0),
            last_missing_millis: t(2),
            kind: GapKind::NoDataBefore(StartReason::PodStarted),
        }
    );
    // Indexes 5..=10 are missing too: a trailing span to the window end, an inside gap.
    assert_eq!(chart.gaps[1].to_millis, t(10));
    assert_eq!(chart.gaps[1].kind, GapKind::Inside);
}

#[test]
fn the_leading_run_says_the_source_has_nothing_older_for_an_older_pod() {
    // The pod was created before the window: the missing start is the source's, not the pod's.
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(2, 1)])],
            &[],
            vec![],
        ),
        Some(1),
    );
    assert_eq!(
        chart.gaps[0].kind,
        GapKind::NoDataBefore(StartReason::SourceHasNothingOlder)
    );
    // Unknown creation time: the same, never a guess at "pod started".
    let unknown = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(2, 1)])],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(
        unknown.gaps[0].kind,
        GapKind::NoDataBefore(StartReason::SourceHasNothingOlder)
    );
}

#[test]
fn the_cpu_axis_is_a_round_number_above_the_peak_with_headroom() {
    // Peak 205m: want 205 + 205/12 = 205 + 17 = 222; the first of 1,2,5,10,...,200,500 at or
    // above 222 is 500. 500 is even: ticks 0, 250, 500.
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(0, 120), (1, 205)])],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(chart.y_max, 500);
    assert_eq!(chart.y_ticks, vec![0, 250, 500]);
}

#[test]
fn an_odd_axis_top_has_no_middle_tick_and_an_empty_chart_has_top_one() {
    // Restarts peak 4: want 4 + 0 = 4, so 5. 5 is odd: ticks 0, 5.
    let chart = build_chart(
        MetricQuery::Restarts,
        &reply(
            vec![series("api", MetricUnit::Count, &[(0, 3), (1, 4)])],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(chart.y_max, 5);
    assert_eq!(chart.y_ticks, vec![0, 5]);
    assert!(chart.steps, "restarts are drawn as steps");
    // No samples: peak 0, want max(0, 1) = 1, ticks 0, 1.
    let empty = build_chart(MetricQuery::Restarts, &reply(vec![], &[], vec![]), None);
    assert_eq!(empty.y_max, 1);
    assert_eq!(empty.y_ticks, vec![0, 1]);
    assert_eq!(empty.header, ChartHeader::NoSamples);
}

#[test]
fn the_memory_axis_rounds_in_mebibytes() {
    // Peak 337_641_472 B = 322 MiB exactly (322 * 1_048_576). want 322 + 322/12 = 322 + 26 =
    // 348 -> 500 MiB = 524_288_000 B. Even: ticks 0, 250 MiB = 262_144_000 B, 500 MiB.
    let chart = build_chart(
        MetricQuery::MemoryWorkingSet,
        &reply(
            vec![series("api", MetricUnit::Bytes, &[(0, 337_641_472)])],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(chart.y_max, 524_288_000);
    assert_eq!(chart.y_ticks, vec![0, 262_144_000, 524_288_000]);
    assert!(!chart.steps);
}

#[test]
fn the_pod_total_is_the_sum_at_the_latest_time_every_series_has() {
    // api: 0..=10 with value 100 at 10. sidecar: 0..=9, value 7 at 9, nothing at 10.
    // Latest common time is 9: api 90 + sidecar 7 = 97 at t(9).
    let api: Vec<(i64, i64)> = (0..=10).map(|i| (i, i * 10)).collect();
    let side: Vec<(i64, i64)> = (0..=9).map(|i| (i, 7)).collect();
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![
                series("sidecar", MetricUnit::Millicores, &side),
                series("api", MetricUnit::Millicores, &api),
            ],
            &[],
            vec![],
        ),
        None,
    );
    assert_eq!(
        chart.header,
        ChartHeader::PodTotal {
            value: 97,
            at_millis: t(9)
        }
    );
    // Lines are sorted by name; "sampled" is the latest sample of any line, t(10).
    let names: Vec<&str> = chart.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["api", "sidecar"]);
    assert_eq!(chart.sampled_at_millis, Some(t(10)));
}

#[test]
fn dropped_series_mean_no_pod_total_and_the_hidden_are_named() {
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(0, 5)])],
            &["worker-9", "worker-10"],
            vec![MetricGap::SeriesDropped {
                series: vec!["x".to_owned()],
            }],
        ),
        None,
    );
    assert_eq!(chart.header, ChartHeader::NoPodTotal { hidden: 2 });
    assert_eq!(
        chart.hidden,
        vec!["worker-10".to_owned(), "worker-9".to_owned()]
    );
    // The dropped gap is shown as the hidden names, not repeated as a note.
    assert_eq!(chart.notes, Vec::<String>::new());
}

#[test]
fn other_partial_lines_stay_as_notes() {
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(0, 5)])],
            &[],
            vec![MetricGap::Warning("slow query".to_owned())],
        ),
        None,
    );
    assert_eq!(
        chart.notes,
        vec!["Prometheus warned: slow query".to_owned()]
    );
}

#[test]
fn hover_reads_the_nearest_sample_and_never_interpolates() {
    // api has 10 at index 2 and 30 at index 4, nothing at 3.
    let chart = build_chart(
        MetricQuery::CpuUsage,
        &reply(
            vec![series("api", MetricUnit::Millicores, &[(2, 10), (4, 30)])],
            &[],
            vec![],
        ),
        None,
    );
    // 25 s past t(2) is nearer t(2) (half a step is 30 s).
    let near = chart.hover(t(2) + 25_000);
    assert_eq!(near.at_millis, t(2));
    assert_eq!(
        near.rows,
        vec![HoverRow {
            name: "api".to_owned(),
            value: Some(10)
        }]
    );
    // At t(3) there is no sample: "no sample", never 20.
    let gap = chart.hover(t(3));
    assert_eq!(gap.at_millis, t(3));
    assert_eq!(gap.rows[0].value, None);
    // Before the window clamps to its start; after clamps to its end.
    assert_eq!(chart.hover(0).at_millis, t(0));
    assert_eq!(chart.hover(i64::MAX / 2).at_millis, t(10));
}

#[test]
fn a_series_without_a_container_label_is_named_by_its_labels() {
    let mut s = series("api", MetricUnit::Millicores, &[(0, 1)]);
    s.labels = BTreeMap::from([("pod".to_owned(), "web-1".to_owned())]);
    let chart = build_chart(MetricQuery::CpuUsage, &reply(vec![s], &[], vec![]), None);
    assert_eq!(chart.lines[0].name, "{pod=\"web-1\"}");
}
