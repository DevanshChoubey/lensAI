//! Reading Prometheus query responses without floating point (Wave 16, rules A1 and A8).
//!
//! A sample's value arrives as a string; it is kept as a validated [`Decimal`] string and turned
//! into an integer unit by the caller (`lensai-api`, through `lensai_core::parse_sample_scaled`).
//! `NaN`, the infinities and anything unreadable are never dropped silently: each is listed in
//! the answer's `skipped`, which makes the answer partial.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use super::PrometheusError;

/// The most series one range answer keeps; more are named in `dropped_series` (the limit of
/// `lensai-registry`'s metric providers, `MAX_SERIES`).
pub const MAX_SERIES: usize = 8;

/// A finite decimal number as Prometheus wrote it: an optional sign, digits with at most one
/// point, an optional exponent. Kept as text so no value passes through a float.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct Decimal(String);

impl Decimal {
    /// `text` if it is a finite decimal number; `None` for `NaN`, the infinities and anything else.
    pub fn parse(text: &str) -> Option<Self> {
        is_decimal(text).then(|| Self(text.to_owned()))
    }

    /// The number as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_decimal(text: &str) -> bool {
    let unsigned = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    let (number, exponent) = match unsigned.find(['e', 'E']) {
        Some(at) => (unsigned.get(..at).unwrap_or(""), unsigned.get(at + 1..)),
        None => (unsigned, None),
    };
    let mut parts = number.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next().unwrap_or("");
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let number_ok = digits(whole) && digits(fraction) && !(whole.is_empty() && fraction.is_empty());
    let exponent_ok = match exponent {
        None => true,
        Some(e) => {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && digits(e)
        }
    };
    number_ok && exponent_ok
}

/// Why a sample was left out of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SkipReason {
    /// `NaN`.
    NaN,
    /// Positive infinity (`Inf` or `+Inf`).
    PosInf,
    /// Negative infinity (`-Inf`).
    NegInf,
    /// The value or the timestamp could not be read.
    Unreadable,
}

/// A sample left out of an answer, with the series it belonged to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Skipped {
    /// The series' labels.
    pub labels: BTreeMap<String, String>,
    /// When, if the timestamp could be read.
    pub at: Option<Decimal>,
    /// Why.
    pub why: SkipReason,
}

/// One row of an instant answer: the labels that identify it, and its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Sample {
    /// The series' labels.
    pub labels: BTreeMap<String, String>,
    /// Its value, finite, as written.
    pub value: Decimal,
}

/// One point of a range series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Point {
    /// Unix seconds, as written (may carry decimals).
    pub at: Decimal,
    /// The value, finite, as written.
    pub value: Decimal,
}

/// One series of a range answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Series {
    /// The series' labels.
    pub labels: BTreeMap<String, String>,
    /// Points, in the order Prometheus gave them (oldest first).
    pub points: Vec<Point>,
}

/// What an instant query answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct InstantAnswer {
    /// The finite samples, sorted by labels (rule A7).
    pub samples: Vec<Sample>,
    /// Samples left out, in the order met.
    pub skipped: Vec<Skipped>,
    /// Warnings Prometheus returned with the data.
    pub warnings: Vec<String>,
}

impl InstantAnswer {
    /// Whether the answer covers less than was asked (rule A1).
    pub fn is_partial(&self) -> bool {
        !self.skipped.is_empty() || !self.warnings.is_empty()
    }
}

/// What a range query answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RangeAnswer {
    /// At most [`MAX_SERIES`] series, sorted by labels (rule A7).
    pub series: Vec<Series>,
    /// Series beyond [`MAX_SERIES`], by labels, sorted.
    pub dropped_series: Vec<BTreeMap<String, String>>,
    /// Samples left out, in the order met.
    pub skipped: Vec<Skipped>,
    /// Warnings Prometheus returned with the data.
    pub warnings: Vec<String>,
}

impl RangeAnswer {
    /// Whether the answer covers less than was asked (rule A1).
    pub fn is_partial(&self) -> bool {
        !self.skipped.is_empty() || !self.warnings.is_empty() || !self.dropped_series.is_empty()
    }
}

/// The envelope checked, the `data` object, its `resultType` and the warnings.
fn envelope(body: &Value) -> Result<(&Value, Option<&str>, Vec<String>), PrometheusError> {
    match body.get("status").and_then(Value::as_str) {
        Some("success") => {}
        Some("error") => {
            let text = |key: &str| {
                body.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            return Err(PrometheusError::Query {
                error_type: text("errorType"),
                error: text("error"),
            });
        }
        _ => return Err(PrometheusError::NotPrometheus),
    }
    let warnings = body
        .get("warnings")
        .and_then(Value::as_array)
        .map(|w| {
            w.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let result = body
        .pointer("/data/result")
        .ok_or(PrometheusError::NoResult)?;
    let kind = body.pointer("/data/resultType").and_then(Value::as_str);
    Ok((result, kind, warnings))
}

fn labels_of(entry: &Value) -> BTreeMap<String, String> {
    entry
        .get("metric")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// A JSON timestamp (a number, possibly fractional) as decimal text.
fn timestamp(value: Option<&Value>) -> Option<Decimal> {
    match value? {
        Value::Number(n) => Decimal::parse(&n.to_string()),
        Value::String(s) => Decimal::parse(s),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    }
}

/// `[<unix_time>, "<value>"]` read: the point, or why it was skipped.
fn read_pair(pair: &Value) -> Result<Point, (Option<Decimal>, SkipReason)> {
    let at = timestamp(pair.get(0));
    let reason = match pair.get(1).and_then(Value::as_str) {
        Some("NaN") => SkipReason::NaN,
        Some("Inf" | "+Inf") => SkipReason::PosInf,
        Some("-Inf") => SkipReason::NegInf,
        Some(text) => match (Decimal::parse(text), at.clone()) {
            (Some(value), Some(at)) => return Ok(Point { at, value }),
            (Some(_) | None, _) => SkipReason::Unreadable,
        },
        None => SkipReason::Unreadable,
    };
    Err((at, reason))
}

/// Read an instant-query response: a vector or a scalar.
///
/// Prometheus reports its own failures in the body (`status: "error"`), so the status field is
/// checked before the data: a failed query is an error, never an empty result.
pub fn parse_instant(body: &Value) -> Result<InstantAnswer, PrometheusError> {
    let (result, kind, warnings) = envelope(body)?;
    let mut answer = InstantAnswer {
        warnings,
        ..InstantAnswer::default()
    };
    let entries: Vec<(BTreeMap<String, String>, &Value)> = match kind {
        Some("vector") | None => result
            .as_array()
            .ok_or(PrometheusError::NoResult)?
            .iter()
            .map(|e| (labels_of(e), e.get("value").unwrap_or(&Value::Null)))
            .collect(),
        // A scalar arrives as `[ts, "value"]` in `result` directly.
        Some("scalar") => vec![(BTreeMap::new(), result)],
        Some(other) => {
            return Err(PrometheusError::ResultType {
                found: other.to_owned(),
                asked: "an instant query",
            })
        }
    };
    for (labels, pair) in entries {
        match read_pair(pair) {
            Ok(point) => answer.samples.push(Sample {
                labels,
                value: point.value,
            }),
            Err((at, why)) => answer.skipped.push(Skipped { labels, at, why }),
        }
    }
    answer.samples.sort_by(|a, b| a.labels.cmp(&b.labels));
    Ok(answer)
}

/// Read a range-query response: a matrix. More than [`MAX_SERIES`] series are cut, the dropped
/// ones named; gaps are left as gaps.
pub fn parse_range(body: &Value) -> Result<RangeAnswer, PrometheusError> {
    let (result, kind, warnings) = envelope(body)?;
    match kind {
        Some("matrix") | None => {}
        Some(other) => {
            return Err(PrometheusError::ResultType {
                found: other.to_owned(),
                asked: "a range query",
            })
        }
    }
    let mut answer = RangeAnswer {
        warnings,
        ..RangeAnswer::default()
    };
    let mut series = Vec::new();
    for entry in result.as_array().ok_or(PrometheusError::NoResult)? {
        let labels = labels_of(entry);
        let mut points = Vec::new();
        match entry.get("values").and_then(Value::as_array) {
            Some(values) => {
                for pair in values {
                    match read_pair(pair) {
                        Ok(point) => points.push(point),
                        Err((at, why)) => answer.skipped.push(Skipped {
                            labels: labels.clone(),
                            at,
                            why,
                        }),
                    }
                }
            }
            None => answer.skipped.push(Skipped {
                labels: labels.clone(),
                at: None,
                why: SkipReason::Unreadable,
            }),
        }
        series.push(Series { labels, points });
    }
    series.sort_by(|a, b| a.labels.cmp(&b.labels));
    if series.len() > MAX_SERIES {
        answer.dropped_series = series
            .split_off(MAX_SERIES)
            .into_iter()
            .map(|s| s.labels)
            .collect();
    }
    answer.series = series;
    Ok(answer)
}
