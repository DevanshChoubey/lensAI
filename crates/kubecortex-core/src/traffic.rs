//! The Traffic section of a workload's Metrics tab (Wave 38): what the user's Prometheus says about
//! the requests a workload's pods serve and the CPU time they are throttled, as plain integers, and
//! the one rule that marks a pod as the odd one out. Pure data and arithmetic; the reads are in
//! `kubecortex-api` and the drawing in the app.

use crate::{MetricQuery, PrometheusEndpoint};
use std::time::SystemTime;

/// One tile's figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TileState {
    /// The newest sample, in the query's unit (`MetricQuery::unit`).
    Value(i64),
    /// The source answers but has no sample for the workload's pods in the window: nothing was
    /// measured, which is not zero.
    NoSamples,
    /// The query cannot be answered, and why (a series is not scraped, the source refused).
    Unsupported(String),
    /// The query failed, as reported.
    Failed(String),
}

/// A tile: one workload-wide figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrafficTile {
    /// Which figure.
    pub query: MetricQuery,
    /// Its state.
    pub state: TileState,
}

/// One pod's figures; `None` is no sample for that figure, never zero.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrafficPod {
    /// The pod's name.
    pub pod: String,
    /// Requests per second, thousandths.
    pub requests: Option<i64>,
    /// The share of 5xx answers, parts per million.
    pub errors: Option<i64>,
    /// The 95th percentile latency, milliseconds.
    pub p95: Option<i64>,
    /// The share of CPU periods throttled, parts per million.
    pub throttled: Option<i64>,
}

/// The figure on which a pod stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OddFigure {
    /// The 95th percentile latency.
    P95,
    /// The 5xx share.
    Errors,
    /// CPU throttling.
    Throttled,
}

impl OddFigure {
    /// The figure's name as the table's column says it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::P95 => "p95",
            Self::Errors => "5xx",
            Self::Throttled => "throttled",
        }
    }
}

/// The pod that stands out from the others, and on which figures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OddPod {
    /// The pod's name.
    pub pod: String,
    /// The figures on which it is far from the others, in table order.
    pub figures: Vec<OddFigure>,
    /// For each of `figures`, the median of the other pods' values in the figure's own unit
    /// (milliseconds, or parts per million).
    pub others: Vec<i64>,
}

/// The least p95 latency, in milliseconds, by which a pod must exceed the others' median.
const P95_MIN_GAP_MILLIS: i64 = 100;
/// How many times the others' median p95 a pod must reach.
const P95_FACTOR: i64 = 4;
/// The least 5xx share, in parts per million, by which a pod must exceed the others' median.
const ERRORS_MIN_GAP_PPM: i64 = 50_000;
/// The least throttled share, in parts per million, by which a pod must exceed the others' median.
const THROTTLED_MIN_GAP_PPM: i64 = 200_000;

/// The lower middle of `values` (the middle one for an odd count); `None` for none.
fn median(mut values: Vec<i64>) -> Option<i64> {
    values.sort_unstable();
    values.get(values.len().checked_sub(1)? / 2).copied()
}

/// Whether `value` is far above the median of the same figure on the other pods. Needs at least
/// two other pods with the figure.
fn far(others: Vec<i64>, value: Option<i64>, test: impl Fn(i64, i64) -> bool) -> Option<i64> {
    let (Some(v), true) = (value, others.len() >= 2) else {
        return None;
    };
    median(others).filter(|m| test(v, *m))
}

fn figures_of(pods: &[TrafficPod], at: usize) -> Vec<(OddFigure, i64)> {
    let Some(me) = pods.get(at) else {
        return Vec::new();
    };
    let others = |get: fn(&TrafficPod) -> Option<i64>| -> Vec<i64> {
        pods.iter()
            .enumerate()
            .filter(|(i, _)| *i != at)
            .filter_map(|(_, p)| get(p))
            .collect()
    };
    let mut found = Vec::new();
    // p95: at least 4 times the others' median and at least 100 ms above it (so 2 ms against
    // 0.4 ms is not odd).
    if let Some(m) = far(others(|p| p.p95), me.p95, |v, m| {
        v >= m.saturating_mul(P95_FACTOR) && v.saturating_sub(m) >= P95_MIN_GAP_MILLIS
    }) {
        found.push((OddFigure::P95, m));
    }
    if let Some(m) = far(others(|p| p.errors), me.errors, |v, m| {
        v.saturating_sub(m) >= ERRORS_MIN_GAP_PPM
    }) {
        found.push((OddFigure::Errors, m));
    }
    if let Some(m) = far(others(|p| p.throttled), me.throttled, |v, m| {
        v.saturating_sub(m) >= THROTTLED_MIN_GAP_PPM
    }) {
        found.push((OddFigure::Throttled, m));
    }
    found
}

/// The odd pod out, by this rule: with at least 3 pods, a pod is far on a figure when at least two
/// other pods have the figure and the pod's value is far above the median of theirs (the lower
/// middle for an even count): for p95 at least 4 times it and at least 100 ms above it; for the 5xx
/// share at least 5 percentage points above it; for throttling at least 20 percentage points above
/// it. If exactly one pod is far on some figure, it is the odd one; if none is, or two or more are,
/// no pod is marked, because there is no single pod to point at.
#[must_use]
pub fn odd_pod_out(pods: &[TrafficPod]) -> Option<OddPod> {
    if pods.len() < 3 {
        return None;
    }
    let mut odd = (0..pods.len()).filter_map(|i| {
        let figures = figures_of(pods, i);
        (!figures.is_empty()).then_some((i, figures))
    });
    let (at, figures) = odd.next()?;
    if odd.next().is_some() {
        return None;
    }
    pods.get(at).map(|p| OddPod {
        pod: p.pod.clone(),
        figures: figures.iter().map(|(f, _)| *f).collect(),
        others: figures.iter().map(|(_, m)| *m).collect(),
    })
}

/// A workload's Traffic section as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrafficReport {
    /// The source asked.
    pub endpoint: PrometheusEndpoint,
    /// When the oldest of the answers was read.
    pub read_at: Option<SystemTime>,
    /// The workload-wide tiles: requests, 5xx share, p50, p95, throttling.
    pub tiles: Vec<TrafficTile>,
    /// One row per pod with any sample, sorted by name.
    pub pods: Vec<TrafficPod>,
    /// The workload's pods that have no sample for any figure, sorted: not zero traffic.
    pub silent: Vec<String>,
    /// The pods beyond what the table keeps (the source answers at most eight series), when some
    /// were left out.
    pub left_out: usize,
    /// The odd pod out, when the rule marks one.
    pub odd: Option<OddPod>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived. The rule is written in the doc comment of `odd_pod_out`; every figure
    // below is worked by hand from it.

    fn pod(
        name: &str,
        p95: Option<i64>,
        errors: Option<i64>,
        throttled: Option<i64>,
    ) -> TrafficPod {
        TrafficPod {
            pod: name.to_owned(),
            requests: Some(10_000),
            errors,
            p95,
            throttled,
        }
    }

    #[test]
    fn a_pod_ten_times_slower_than_two_alike_pods_is_the_odd_one() {
        // Others' p95: 40 ms and 44 ms; lower middle of [40, 44] is 40. 480 >= 4 * 40 = 160 and
        // 480 - 40 = 440 >= 100, so "c" is far. "a" against [44, 480]: median 44; 40 < 176, not far.
        let pods = [
            pod("a", Some(40), None, None),
            pod("b", Some(44), None, None),
            pod("c", Some(480), None, None),
        ];
        let odd = odd_pod_out(&pods);
        assert_eq!(
            odd,
            Some(OddPod {
                pod: "c".to_owned(),
                figures: vec![OddFigure::P95],
                others: vec![40]
            })
        );
    }

    #[test]
    fn a_slow_pod_that_is_only_a_few_milliseconds_slower_is_not_odd() {
        // Others [1, 1]: median 1. 5 >= 4 but 5 - 1 = 4 < 100 ms, so not far.
        let pods = [
            pod("a", Some(1), None, None),
            pod("b", Some(1), None, None),
            pod("c", Some(5), None, None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn four_times_the_median_but_under_100_ms_above_it_is_not_odd() {
        // Others [20, 20]: 4 * 20 = 80 <= 90 (reaches the factor), 90 - 20 = 70 < 100.
        let pods = [
            pod("a", Some(20), None, None),
            pod("b", Some(20), None, None),
            pod("c", Some(90), None, None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn errors_are_far_at_five_points_above_the_others_median() {
        // Others [1_000, 2_000] ppm: lower middle 1_000. 51_000 - 1_000 = 50_000 >= 50_000: far.
        let pods = [
            pod("a", None, Some(1_000), None),
            pod("b", None, Some(2_000), None),
            pod("c", None, Some(51_000), None),
        ];
        assert_eq!(odd_pod_out(&pods).map(|o| o.pod), Some("c".to_owned()));
        // One ppm less is 49_999 < 50_000: not far.
        let pods = [
            pod("a", None, Some(1_000), None),
            pod("b", None, Some(2_000), None),
            pod("c", None, Some(50_999), None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn throttling_is_far_at_twenty_points_above_the_others_median() {
        // Others [0, 100_000]: lower middle 0. 200_000 - 0 >= 200_000: far.
        let pods = [
            pod("a", None, None, Some(0)),
            pod("b", None, None, Some(100_000)),
            pod("c", None, None, Some(200_000)),
        ];
        let odd = odd_pod_out(&pods);
        assert_eq!(
            odd.map(|o| (o.pod, o.figures)),
            Some(("c".to_owned(), vec![OddFigure::Throttled]))
        );
    }

    #[test]
    fn two_far_pods_mark_no_one() {
        // "c" and "d" are both slow: for "c" the others are [40, 44, 480] -> median 44, 480 far.
        // For "d" the same. Two far pods, so neither is marked.
        let pods = [
            pod("a", Some(40), None, None),
            pod("b", Some(44), None, None),
            pod("c", Some(480), None, None),
            pod("d", Some(500), None, None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn fewer_than_three_pods_mark_no_one() {
        let pods = [
            pod("a", Some(1), None, None),
            pod("b", Some(900), None, None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn a_pod_without_a_figure_is_not_judged_on_it_and_does_not_count_as_zero() {
        // Only "c" has a p95: the others have none (two others with the figure are needed).
        let pods = [
            pod("a", None, None, None),
            pod("b", None, None, None),
            pod("c", Some(900), None, None),
        ];
        assert_eq!(odd_pod_out(&pods), None);
    }

    #[test]
    fn one_pod_far_on_two_figures_lists_both_in_table_order() {
        let pods = [
            pod("a", Some(40), Some(0), None),
            pod("b", Some(44), Some(0), None),
            pod("c", Some(480), Some(300_000), None),
        ];
        let odd = odd_pod_out(&pods);
        assert_eq!(
            odd.map(|o| o.figures),
            Some(vec![OddFigure::P95, OddFigure::Errors])
        );
    }
}
