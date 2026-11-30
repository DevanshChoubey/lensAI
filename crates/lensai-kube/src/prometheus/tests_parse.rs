//! Reading Prometheus query responses (Wave 16 phase 0).
//!
//! Provenance: `derived` from the Prometheus HTTP API page,
//! <https://prometheus.io/docs/prometheus/latest/querying/api/>, read 2026-12-01:
//! - the envelope is `{"status": "success" | "error", "data", "errorType", "error", "warnings",
//!   "infos"}`, `errorType` and `error` set only when `status` is `"error"`;
//! - "An array of warnings may be returned if there are errors that do not inhibit the request
//!   execution", with the data that was collected;
//! - `data` is `{"resultType": "matrix" | "vector" | "scalar" | "string", "result"}`; a vector
//!   entry is `{"metric", "value": [<unix_time>, "<sample_value>"]}`, a matrix entry
//!   `{"metric", "values": [[<unix_time>, "<sample_value>"], ...]}`, a scalar
//!   `[<unix_time>, "<scalar_value>"]`;
//! - sample values are quoted strings because JSON cannot carry "`NaN`, `Inf`, and `-Inf`"; the
//!   page's only exponent example is `"1e+00"`; output timestamps are Unix seconds and the page's
//!   example is fractional (`1435781451.781`).
//!
//! The literal `+Inf` spelling is not on the page: tests that use it are `pending` for that one
//! spelling. Real cluster recordings are `pending` (no owner-run cluster yet). Expected values are
//! written by hand from the JSON in each test.

use super::parse::{parse_instant, parse_range, Decimal, SkipReason};
use super::PrometheusError;
use serde_json::json;

fn dec(text: &str) -> Decimal {
    Decimal::parse(text).expect("a decimal in a test")
}

#[test]
fn an_error_inside_a_200_is_a_typed_error() {
    // The envelope says `status: "error"` with `errorType` and `error`. Whatever the HTTP code,
    // that is Prometheus refusing the query, never an empty result.
    let body =
        json!({ "status": "error", "errorType": "bad_data", "error": "parse error at char 4" });
    assert_eq!(
        parse_instant(&body),
        Err(PrometheusError::Query {
            error_type: "bad_data".into(),
            error: "parse error at char 4".into(),
        })
    );
    assert_eq!(
        parse_range(&body),
        Err(PrometheusError::Query {
            error_type: "bad_data".into(),
            error: "parse error at char 4".into(),
        })
    );
}

#[test]
fn a_body_that_is_not_an_envelope_is_not_prometheus() {
    assert_eq!(
        parse_instant(&json!({ "hello": "world" })),
        Err(PrometheusError::NotPrometheus)
    );
    assert_eq!(
        parse_instant(&json!({ "status": "success", "data": {} })),
        Err(PrometheusError::NoResult)
    );
}

#[test]
fn a_scalar_is_one_unlabelled_sample() {
    // `[<unix_time>, "<scalar_value>"]`: one sample, no labels, value "2".
    let body = json!({ "status": "success", "data": { "resultType": "scalar", "result": [1435781451.781, "2"] } });
    let answer = parse_instant(&body).unwrap();
    assert_eq!(answer.samples.len(), 1);
    assert!(answer.samples[0].labels.is_empty());
    assert_eq!(answer.samples[0].value, dec("2"));
    assert!(!answer.is_partial());
}

#[test]
fn a_non_finite_scalar_is_partial_not_empty_and_not_ok() {
    let body =
        json!({ "status": "success", "data": { "resultType": "scalar", "result": [1.0, "NaN"] } });
    let answer = parse_instant(&body).unwrap();
    assert!(answer.samples.is_empty());
    assert!(answer.is_partial());
    assert_eq!(answer.skipped[0].why, SkipReason::NaN);
}

#[test]
fn nan_and_infinities_in_a_vector_make_it_partial() {
    // Three non-finite samples ("NaN", "Inf" and "-Inf" as the page names them) and one finite.
    // The finite one is kept; the others are listed as skipped with their labels.
    let body = json!({
        "status": "success",
        "data": { "resultType": "vector", "result": [
            { "metric": { "pod": "a" }, "value": [1.0, "NaN"] },
            { "metric": { "pod": "b" }, "value": [1.0, "Inf"] },
            { "metric": { "pod": "c" }, "value": [1.0, "-Inf"] },
            { "metric": { "pod": "d" }, "value": [1.0, "7"] }
        ]}
    });
    let answer = parse_instant(&body).unwrap();
    assert_eq!(answer.samples.len(), 1);
    assert_eq!(answer.samples[0].labels["pod"], "d");
    assert_eq!(answer.samples[0].value, dec("7"));
    let why: Vec<(String, SkipReason)> = answer
        .skipped
        .iter()
        .map(|s| (s.labels["pod"].clone(), s.why))
        .collect();
    assert_eq!(
        why,
        vec![
            ("a".into(), SkipReason::NaN),
            ("b".into(), SkipReason::PosInf),
            ("c".into(), SkipReason::NegInf),
        ]
    );
    assert!(answer.is_partial());
}

#[test]
fn plus_inf_spelling_is_non_finite() {
    // `pending`: the "+Inf" spelling is not on the page; read as positive infinity, not a number.
    let body = json!({ "status": "success", "data": { "resultType": "vector", "result": [
        { "metric": {}, "value": [1.0, "+Inf"] }
    ]}});
    let answer = parse_instant(&body).unwrap();
    assert_eq!(answer.skipped[0].why, SkipReason::PosInf);
}

#[test]
fn an_unreadable_value_is_partial() {
    let body = json!({ "status": "success", "data": { "resultType": "vector", "result": [
        { "metric": { "pod": "a" }, "value": [1.0, "not-a-number"] },
        { "metric": { "pod": "b" }, "value": [1.0, 5] },
        { "metric": { "pod": "c" } }
    ]}});
    let answer = parse_instant(&body).unwrap();
    assert!(answer.samples.is_empty());
    assert_eq!(answer.skipped.len(), 3);
    assert!(answer
        .skipped
        .iter()
        .all(|s| s.why == SkipReason::Unreadable));
}

#[test]
fn exponent_values_are_kept_as_written() {
    // The page's "1e+00" is a valid decimal; it is kept as text, converted to an integer unit
    // only by the caller (lensai-api, through lensai-core's exact parser).
    let body = json!({ "status": "success", "data": { "resultType": "vector", "result": [
        { "metric": {}, "value": [1.0, "1e+00"] },
        { "metric": { "x": "y" }, "value": [1.0, "2.5E-3"] }
    ]}});
    let answer = parse_instant(&body).unwrap();
    let values: Vec<&str> = answer.samples.iter().map(|s| s.value.as_str()).collect();
    assert_eq!(values, vec!["1e+00", "2.5E-3"]);
}

#[test]
fn warnings_make_an_answer_partial() {
    // Warnings mean "errors that do not inhibit the request execution": the data is returned,
    // and the answer says it may be incomplete.
    let body = json!({ "status": "success", "warnings": ["store gateway timed out"],
        "data": { "resultType": "vector", "result": [ { "metric": {}, "value": [1.0, "1"] } ] } });
    let answer = parse_instant(&body).unwrap();
    assert_eq!(answer.warnings, vec!["store gateway timed out".to_string()]);
    assert!(answer.is_partial());
}

#[test]
fn an_instant_query_refuses_a_matrix() {
    let body = json!({ "status": "success", "data": { "resultType": "matrix", "result": [] } });
    assert_eq!(
        parse_instant(&body),
        Err(PrometheusError::ResultType {
            found: "matrix".into(),
            asked: "an instant query",
        })
    );
}

#[test]
fn an_empty_matrix_is_no_series_and_complete() {
    // An empty result is a successful answer with no series (the probe, not this parser, says
    // whether an exporter is missing).
    let body = json!({ "status": "success", "data": { "resultType": "matrix", "result": [] } });
    let answer = parse_range(&body).unwrap();
    assert!(answer.series.is_empty());
    assert!(!answer.is_partial());
}

#[test]
fn a_matrix_keeps_points_in_order_and_skips_bad_ones() {
    // Points at 1435781430.781, ...445.781 and ...460.781: the middle one is NaN, so the series has
    // two points and the answer is partial with one skipped sample at ...445.781.
    let body = json!({ "status": "success", "data": { "resultType": "matrix", "result": [
        { "metric": { "pod": "web-0" }, "values": [
            [1435781430.781, "1"], [1435781445.781, "NaN"], [1435781460.781, "0.5"]
        ]}
    ]}});
    let answer = parse_range(&body).unwrap();
    assert_eq!(answer.series.len(), 1);
    let points: Vec<(&str, &str)> = answer.series[0]
        .points
        .iter()
        .map(|p| (p.at.as_str(), p.value.as_str()))
        .collect();
    assert_eq!(
        points,
        vec![("1435781430.781", "1"), ("1435781460.781", "0.5")]
    );
    assert_eq!(answer.skipped.len(), 1);
    assert_eq!(
        answer.skipped[0].at.as_ref().map(Decimal::as_str),
        Some("1435781445.781")
    );
    assert!(answer.is_partial());
}

#[test]
fn a_range_query_refuses_a_vector() {
    let body = json!({ "status": "success", "data": { "resultType": "vector", "result": [] } });
    assert_eq!(
        parse_range(&body),
        Err(PrometheusError::ResultType {
            found: "vector".into(),
            asked: "a range query",
        })
    );
}

#[test]
fn more_than_eight_series_are_cut_and_named() {
    // Ten series, pod "p00" to "p09", given out of order. Sorted by labels, the first eight
    // ("p00" to "p07") are kept and "p08", "p09" are named as dropped (limit from
    // lensai-registry providers.rs: MAX_SERIES = 8).
    let mut result = Vec::new();
    for i in (0..10).rev() {
        result.push(json!({ "metric": { "pod": format!("p{i:02}") }, "values": [[1.0, "1"]] }));
    }
    let body = json!({ "status": "success", "data": { "resultType": "matrix", "result": result } });
    let answer = parse_range(&body).unwrap();
    let kept: Vec<&str> = answer
        .series
        .iter()
        .map(|s| s.labels["pod"].as_str())
        .collect();
    assert_eq!(
        kept,
        vec!["p00", "p01", "p02", "p03", "p04", "p05", "p06", "p07"]
    );
    let dropped: Vec<&str> = answer
        .dropped_series
        .iter()
        .map(|l| l["pod"].as_str())
        .collect();
    assert_eq!(dropped, vec!["p08", "p09"]);
    assert!(answer.is_partial());
}

#[test]
fn decimals_follow_the_number_grammar() {
    for good in [
        "0", "7", "-1.5", "+2", "1e+00", "2.5E-3", "41.2", ".5", "1.",
    ] {
        assert!(Decimal::parse(good).is_some(), "{good:?}");
    }
    for bad in [
        "", "NaN", "Inf", "+Inf", "-Inf", "1e", "e3", ".", "1.2.3", "0x1", "1 ", "250m", "--1",
    ] {
        assert!(Decimal::parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn damaged_bodies_never_panic() {
    // Deterministic stand-in for a fuzz target (none exists in the repo): every prefix of a
    // valid body, and a few wrong shapes, parse to a value or an error, never a panic.
    let full = json!({ "status": "success", "warnings": ["w"], "data": { "resultType": "matrix", "result": [
        { "metric": { "a": "b" }, "values": [[1.5, "1"], [2, "NaN"], ["x", "2"], [3]] }
    ]}})
    .to_string();
    for end in 0..full.len() {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&full[..end]) {
            let _ = parse_range(&value);
            let _ = parse_instant(&value);
        }
    }
    for shape in [
        json!(null),
        json!([]),
        json!({ "status": 1 }),
        json!({ "status": "success", "data": { "resultType": "vector", "result": 5 } }),
        json!({ "status": "success", "data": { "resultType": "matrix", "result": [ { "values": 1 } ] } }),
        json!({ "status": "success", "data": { "resultType": "scalar", "result": [] } }),
    ] {
        let _ = parse_range(&shape);
        let _ = parse_instant(&shape);
    }
}
