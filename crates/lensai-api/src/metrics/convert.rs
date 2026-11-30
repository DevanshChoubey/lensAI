//! Range answers to [`MetricSeries`] and gaps, and proxy failures to source states (Wave 16).
//!
//! Values go from Prometheus's decimal text to integers through
//! [`lensai_core::parse_sample_scaled`] (exact, rounded up; rule A8). Of more than [`MAX_SERIES`]
//! series the ones with the highest peak are drawn and the rest named (owner decision
//! 2026-12-01); nothing here sums the drawn series into a total.

use std::collections::{BTreeMap, BTreeSet};

use lensai_core::{
    MAX_SERIES, MetricGap, MetricPoint, MetricQuery, MetricSeries, MetricsSourceStatus,
    PortForwardAccess, ResultScope, SampleError, SampleValue, parse_sample_scaled,
};
use lensai_kube::prometheus::{InstantAnswer, ProxyFailure, RangeAnswer, SkipReason};

/// The power of ten that turns Unix seconds into milliseconds.
const MILLIS_SCALE: u32 = 3;

/// A range answer in lensAI's units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricAnswer {
    /// At most [`MAX_SERIES`] series, those with the highest peak, sorted by labels.
    pub series: Vec<MetricSeries>,
    /// What is left out, sorted.
    pub gaps: Vec<MetricGap>,
}

impl MetricAnswer {
    /// `Complete` with no gaps; otherwise `Partial`, one line per gap, sorted (rule A7).
    #[must_use]
    pub fn scope(&self) -> ResultScope {
        if self.gaps.is_empty() {
            return ResultScope::Complete;
        }
        let mut missing: Vec<String> = self.gaps.iter().map(MetricGap::describe).collect();
        missing.sort();
        ResultScope::Partial { missing }
    }
}

/// `{label="value",...}`, the way gaps name a series.
fn series_name(labels: &BTreeMap<String, String>) -> String {
    let inner: Vec<String> = labels
        .iter()
        .map(|(k, v)| format!("{k}=\"{}\"", v.escape_debug()))
        .collect();
    format!("{{{}}}", inner.join(","))
}

#[derive(Default)]
struct Lost {
    non_finite: u32,
    unreadable: u32,
}

fn integer(text: &str, scale: u32) -> Option<i64> {
    match parse_sample_scaled(text, scale) {
        Ok(SampleValue::Value(v)) => Some(v),
        Ok(SampleValue::NonFinite(_)) | Err(SampleError::Invalid | SampleError::Overflow) => None,
    }
}

/// Convert a range answer for `query`.
#[must_use]
pub fn convert_range(query: MetricQuery, answer: &RangeAnswer) -> MetricAnswer {
    let unit = query.unit();
    let mut lost: BTreeMap<String, Lost> = BTreeMap::new();
    for skipped in &answer.skipped {
        let entry = lost.entry(series_name(&skipped.labels)).or_default();
        match skipped.why {
            SkipReason::NaN | SkipReason::PosInf | SkipReason::NegInf => {
                entry.non_finite = entry.non_finite.saturating_add(1);
            }
            SkipReason::Unreadable => entry.unreadable = entry.unreadable.saturating_add(1),
        }
    }
    let mut converted: Vec<MetricSeries> = Vec::with_capacity(answer.series.len());
    for series in &answer.series {
        let mut points = Vec::with_capacity(series.points.len());
        for point in &series.points {
            if let (Some(at_millis), Some(value)) = (
                integer(point.at.as_str(), MILLIS_SCALE),
                integer(point.value.as_str(), unit.scale()),
            ) {
                points.push(MetricPoint { at_millis, value });
            } else {
                let entry = lost.entry(series_name(&series.labels)).or_default();
                entry.unreadable = entry.unreadable.saturating_add(1);
            }
        }
        converted.push(MetricSeries {
            labels: series.labels.clone(),
            unit,
            points,
        });
    }

    let mut gaps = Vec::new();
    for (series, counts) in lost {
        if counts.non_finite > 0 {
            gaps.push(MetricGap::NonFiniteSamples {
                series: series.clone(),
                count: counts.non_finite,
            });
        }
        if counts.unreadable > 0 {
            gaps.push(MetricGap::UnreadableSamples {
                series,
                count: counts.unreadable,
            });
        }
    }

    // Highest peak first; a series with no points ranks below every value; ties by labels.
    converted.sort_by(|a, b| {
        let peak = |s: &MetricSeries| s.points.iter().map(|p| p.value).max();
        peak(b).cmp(&peak(a)).then_with(|| a.labels.cmp(&b.labels))
    });
    if converted.len() > MAX_SERIES {
        let mut dropped: Vec<String> = converted
            .split_off(MAX_SERIES)
            .iter()
            .map(|s| series_name(&s.labels))
            .collect();
        dropped.sort();
        gaps.push(MetricGap::SeriesDropped { series: dropped });
    }
    converted.sort_by(|a, b| a.labels.cmp(&b.labels));

    gaps.extend(answer.warnings.iter().cloned().map(MetricGap::Warning));
    gaps.sort();
    MetricAnswer {
        series: converted,
        gaps,
    }
}

/// The metric names a probe answer counted (its `__name__` labels).
#[must_use]
pub fn present_names(answer: &InstantAnswer) -> BTreeSet<String> {
    answer
        .samples
        .iter()
        .filter_map(|s| s.labels.get("__name__").cloned())
        .collect()
}

/// What a service-proxy failure means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureVerdict {
    /// A state of the metrics source.
    Source(MetricsSourceStatus),
    /// The API server refused the context's credentials: the context's sign-in has expired, not
    /// the metrics source.
    ContextAuthExpired {
        /// The API server's message.
        message: String,
    },
}

/// Classify `failure`. `port_forward` is the `pods/portforward` review's answer, asked after a
/// forbidden proxy or a control plane that cannot reach the pod (owner decisions 2026-12-01); it
/// decides whether port-forward is offered.
#[must_use]
pub fn classify_failure(failure: &ProxyFailure, port_forward: PortForwardAccess) -> FailureVerdict {
    let status = match failure {
        ProxyFailure::Forbidden { message } => MetricsSourceStatus::ProxyForbidden {
            detail: message.clone(),
            port_forward,
        },
        ProxyFailure::ApiServerUnauthorized { message } => {
            return FailureVerdict::ContextAuthExpired {
                message: message.clone(),
            };
        }
        ProxyFailure::BackendAuthRefused { status } => {
            MetricsSourceStatus::BackendAuthRefused { status: *status }
        }
        ProxyFailure::ControlPlaneCannotReach { detail } => {
            MetricsSourceStatus::ControlPlaneCannotReach {
                detail: detail.clone(),
                port_forward,
            }
        }
        ProxyFailure::NoEndpoints { detail } => MetricsSourceStatus::Unreachable {
            detail: format!("no ready endpoints: {detail}"),
        },
        ProxyFailure::ServiceNotFound { message } => MetricsSourceStatus::Unreachable {
            detail: format!("Service not found: {message}"),
        },
        ProxyFailure::Unexpected { status, detail } => MetricsSourceStatus::Unreachable {
            detail: format!("HTTP {status}: {detail}"),
        },
    };
    FailureVerdict::Source(status)
}
