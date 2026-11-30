//! A range answer as a chart: the lines (never joined over a missing sample), the missing runs
//! (hatched and named, never filled), the integer axis and the header (Wave 16 phase 1).
//!
//! Everything here is integers: times in Unix milliseconds, values in the query's unit. The app
//! only maps them to pixels (rule A8: pixel geometry may use `f32`, a shown number never does).
//! The header's pod total is the sum of the drawn series at one sample time and is never shown
//! when series were dropped (owner decision 14: a partial sum would be a wrong number).

use std::collections::{BTreeMap, BTreeSet};

use lensai_core::{ForwardedPod, MetricGap, MetricPoint, MetricQuery, MetricSeries, MetricUnit};

use super::MetricAnswer;

/// One range answer as the backend returns it: the window asked for, the converted answer, the
/// labels of the series not drawn, and the forwarded pod when the transport is a port-forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeReply {
    /// The window's start, Unix seconds (aligned to the step).
    pub start_seconds: u64,
    /// The window's end, Unix seconds (aligned to the step).
    pub end_seconds: u64,
    /// The step, seconds.
    pub step_seconds: u64,
    /// The answer in lensAI's units, at most eight series.
    pub answer: MetricAnswer,
    /// The labels of the series beyond eight, those with the lowest peaks, sorted.
    pub dropped: Vec<BTreeMap<String, String>>,
    /// The pod a port-forward went to, and the pod it replaced when lensAI reconnected.
    pub forwarded: Option<ForwardedPod>,
}

/// Why there is no data before the first sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartReason {
    /// The pod started then.
    PodStarted,
    /// The source has nothing older (retention), or did not record the pod before then.
    SourceHasNothingOlder,
}

/// What a missing run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapKind {
    /// The run at the start of the window: "no data before T".
    NoDataBefore(StartReason),
    /// A run inside the data: "gap".
    Inside,
}

/// A run of sample times where no drawn series has a sample. Drawn hatched and named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapSpan {
    /// The hatched area's left edge: half a step before the first missing time (or the start).
    pub from_millis: i64,
    /// The hatched area's right edge: half a step after the last missing time (or the end).
    pub to_millis: i64,
    /// The first sample time with no sample.
    pub first_missing_millis: i64,
    /// The last sample time with no sample.
    pub last_missing_millis: i64,
    /// What it is.
    pub kind: GapKind,
}

/// One drawn series: its name and its runs of consecutive samples. Two runs are never joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartLine {
    /// The container (or the series labels when there is no `container` label).
    pub name: String,
    /// Runs of samples one step apart, oldest first.
    pub runs: Vec<Vec<MetricPoint>>,
}

/// The header figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChartHeader {
    /// The sum of every drawn series at one sample time, the latest at which all have one.
    PodTotal {
        /// The sum.
        value: i64,
        /// The sample time.
        at_millis: i64,
    },
    /// Series were dropped: no total, and how many were not drawn.
    NoPodTotal {
        /// How many series were not drawn.
        hidden: usize,
    },
    /// No sample time has every drawn series (or there are no samples).
    NoSamples,
}

/// One row of the hover read-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverRow {
    /// The series.
    pub name: String,
    /// Its sample at that time, or `None` ("no sample"). Never interpolated.
    pub value: Option<i64>,
}

/// The hover read-out at the sample time nearest the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    /// The sample time.
    pub at_millis: i64,
    /// One row per drawn series, in line order.
    pub rows: Vec<HoverRow>,
}

/// A chart ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartModel {
    /// The query.
    pub query: MetricQuery,
    /// The values' unit.
    pub unit: MetricUnit,
    /// The window's start, Unix milliseconds.
    pub start_millis: i64,
    /// The window's end, Unix milliseconds.
    pub end_millis: i64,
    /// The step, milliseconds.
    pub step_millis: i64,
    /// The drawn series, sorted by name.
    pub lines: Vec<ChartLine>,
    /// The missing runs, oldest first.
    pub gaps: Vec<GapSpan>,
    /// The top of the value axis, in the unit (a round number of the shown unit).
    pub y_max: i64,
    /// The value axis ticks, bottom first, in the unit.
    pub y_ticks: Vec<i64>,
    /// The time axis ticks, Unix milliseconds: five sample times evenly spread.
    pub x_ticks: Vec<i64>,
    /// The header figure.
    pub header: ChartHeader,
    /// The series not drawn (the lowest peaks), by name, sorted.
    pub hidden: Vec<String>,
    /// Drawn as steps (counts such as restarts), not as sloped lines.
    pub steps: bool,
    /// The latest sample time of any drawn series: "sampled T".
    pub sampled_at_millis: Option<i64>,
    /// How many sample times the window has.
    pub points: usize,
    /// Other partial-answer lines (non-finite or unreadable samples, Prometheus warnings).
    pub notes: Vec<String>,
}

fn millis(seconds: u64) -> i64 {
    i64::try_from(seconds)
        .unwrap_or(i64::MAX)
        .saturating_mul(1000)
}

/// A series' name: its `container` label, else its labels as `{k="v",...}`.
fn name_of(labels: &BTreeMap<String, String>) -> String {
    if let Some(container) = labels.get("container") {
        return container.clone();
    }
    let inner: Vec<String> = labels.iter().map(|(k, v)| format!("{k}=\"{v}\"")).collect();
    format!("{{{}}}", inner.join(","))
}

/// Splits points into runs one step apart.
fn runs(points: &[MetricPoint], step: i64) -> Vec<Vec<MetricPoint>> {
    let mut out: Vec<Vec<MetricPoint>> = Vec::new();
    for point in points {
        let joins = out
            .last()
            .and_then(|run| run.last())
            .is_some_and(|last| point.at_millis.saturating_sub(last.at_millis) <= step);
        match out.last_mut() {
            Some(run) if joins => run.push(*point),
            Some(_) | None => out.push(vec![*point]),
        }
    }
    out
}

/// The smallest of 1, 2, 5, 10, 20, 50, ... that leaves headroom over `top` (a twelfth), at
/// least 1.
fn nice(top: i64) -> i64 {
    let want = top.saturating_add(top / 12).max(1);
    let mut scale: i64 = 1;
    loop {
        for m in [1_i64, 2, 5] {
            let candidate = m.saturating_mul(scale);
            if candidate >= want {
                return candidate;
            }
        }
        match scale.checked_mul(10) {
            Some(next) => scale = next,
            None => return i64::MAX,
        }
    }
}

/// The bytes in one MiB: memory axes round in MiB, the shown unit.
const MIB: i64 = 1024 * 1024;

/// The axis top and ticks for `peak`, round in the shown unit (MiB for bytes).
fn axis(unit: MetricUnit, peak: i64) -> (i64, Vec<i64>) {
    let per = match unit {
        MetricUnit::Bytes => MIB,
        MetricUnit::Millicores | MetricUnit::BytesPerSecond | MetricUnit::Count => 1,
    };
    let shown_peak = peak.max(0).saturating_add(per - 1) / per;
    let top_shown = nice(shown_peak);
    let top = top_shown.saturating_mul(per);
    let ticks = if top_shown % 2 == 0 {
        vec![0, top / 2, top]
    } else {
        vec![0, top]
    };
    (top, ticks)
}

/// The missing runs over the window's sample times, where no drawn series has a sample.
fn gaps_of(
    lines: &[&MetricSeries],
    start: i64,
    step: i64,
    count: usize,
    pod_started_millis: Option<i64>,
) -> Vec<GapSpan> {
    let present: BTreeSet<i64> = lines
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.at_millis))
        .collect();
    let time = |i: usize| start.saturating_add(step.saturating_mul(i64::try_from(i).unwrap_or(0)));
    let end = time(count.saturating_sub(1));
    let half = step / 2;
    let mut out = Vec::new();
    let mut i = 0;
    while i < count {
        if present.contains(&time(i)) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < count && !present.contains(&time(j + 1)) {
            j += 1;
        }
        let kind = if i == 0 {
            // The pod started inside the window, after its first sample time: that is why.
            let started_inside = pod_started_millis.is_some_and(|s| s > time(0));
            GapKind::NoDataBefore(if started_inside {
                StartReason::PodStarted
            } else {
                StartReason::SourceHasNothingOlder
            })
        } else {
            GapKind::Inside
        };
        out.push(GapSpan {
            from_millis: if i == 0 { start } else { time(i) - half },
            to_millis: if j + 1 == count { end } else { time(j) + half },
            first_missing_millis: time(i),
            last_missing_millis: time(j),
            kind,
        });
        i = j + 1;
    }
    out
}

/// The header: the sum at the latest sample time every drawn series has, unless series were
/// dropped.
fn header_of(lines: &[&MetricSeries], hidden: usize) -> ChartHeader {
    if hidden > 0 {
        return ChartHeader::NoPodTotal { hidden };
    }
    let Some((first, rest)) = lines.split_first() else {
        return ChartHeader::NoSamples;
    };
    let common = first.points.iter().rev().find(|p| {
        rest.iter()
            .all(|s| s.points.iter().any(|q| q.at_millis == p.at_millis))
    });
    let Some(at) = common.map(|p| p.at_millis) else {
        return ChartHeader::NoSamples;
    };
    let value = lines
        .iter()
        .filter_map(|s| s.points.iter().find(|p| p.at_millis == at))
        .fold(0_i64, |sum, p| sum.saturating_add(p.value));
    ChartHeader::PodTotal {
        value,
        at_millis: at,
    }
}

/// Builds the chart for `query` from `reply`. `pod_started_millis` (the pod's creation time)
/// tells "the pod started then" apart from "the source has nothing older".
#[must_use]
pub fn build_chart(
    query: MetricQuery,
    reply: &RangeReply,
    pod_started_millis: Option<i64>,
) -> ChartModel {
    let start = millis(reply.start_seconds);
    let end = millis(reply.end_seconds);
    let step = millis(reply.step_seconds).max(1);
    let span = end.saturating_sub(start).max(0);
    let count = usize::try_from(span / step).unwrap_or(0).saturating_add(1);
    let mut drawn: Vec<&MetricSeries> = reply.answer.series.iter().collect();
    drawn.sort_by_key(|s| name_of(&s.labels));
    let lines: Vec<ChartLine> = drawn
        .iter()
        .map(|s| ChartLine {
            name: name_of(&s.labels),
            runs: runs(&s.points, step),
        })
        .collect();
    let peak = drawn
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.value))
        .max()
        .unwrap_or(0);
    let (y_max, y_ticks) = axis(query.unit(), peak);
    let mut hidden: Vec<String> = reply.dropped.iter().map(name_of).collect();
    hidden.sort();
    let last_index = i64::try_from(count.saturating_sub(1)).unwrap_or(0);
    let x_ticks = (0..5_i64)
        .map(|k| start.saturating_add(step.saturating_mul(k.saturating_mul(last_index) / 4)))
        .collect();
    let notes = reply
        .answer
        .gaps
        .iter()
        .filter(|g| match g {
            MetricGap::SeriesDropped { .. } | MetricGap::NoDataBefore { .. } => false,
            MetricGap::NonFiniteSamples { .. }
            | MetricGap::UnreadableSamples { .. }
            | MetricGap::Warning(_) => true,
        })
        .map(MetricGap::describe)
        .collect();
    ChartModel {
        query,
        unit: query.unit(),
        start_millis: start,
        end_millis: end,
        step_millis: step,
        gaps: gaps_of(&drawn, start, step, count, pod_started_millis),
        header: header_of(&drawn, hidden.len()),
        sampled_at_millis: drawn
            .iter()
            .filter_map(|s| s.points.last().map(|p| p.at_millis))
            .max(),
        lines,
        y_max,
        y_ticks,
        x_ticks,
        hidden,
        steps: matches!(query, MetricQuery::Restarts | MetricQuery::OomKills),
        points: count,
        notes,
    }
}

impl ChartModel {
    /// The sample time nearest `at_millis` (clamped to the window).
    #[must_use]
    pub fn nearest_time(&self, at_millis: i64) -> i64 {
        let offset = at_millis
            .saturating_sub(self.start_millis)
            .clamp(0, self.end_millis.saturating_sub(self.start_millis));
        let index = offset.saturating_add(self.step_millis / 2) / self.step_millis;
        self.start_millis
            .saturating_add(index.saturating_mul(self.step_millis))
    }

    /// The read-out at the sample time nearest `at_millis`: each drawn series' sample there, or
    /// "no sample". Never a value between samples.
    #[must_use]
    pub fn hover(&self, at_millis: i64) -> Hover {
        let at = self.nearest_time(at_millis);
        let rows = self
            .lines
            .iter()
            .map(|line| HoverRow {
                name: line.name.clone(),
                value: line
                    .runs
                    .iter()
                    .flatten()
                    .find(|p| p.at_millis == at)
                    .map(|p| p.value),
            })
            .collect();
        Hover {
            at_millis: at,
            rows,
        }
    }
}
