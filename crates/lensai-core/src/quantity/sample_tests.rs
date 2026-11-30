//! Prometheus sample values (Wave 16, rule A8).
//!
//! Provenance: `derived`. The Prometheus HTTP API page
//! (<https://prometheus.io/docs/prometheus/latest/querying/api/>, read 2026-12-01) says sample values
//! are "transferred as quoted JSON strings rather than raw numbers" because JSON cannot carry
//! "`NaN`, `Inf`, and `-Inf`", and shows the value `"1e+00"` (in the `/rules` and `/alerts`
//! examples). The literal spelling `+Inf` is not on that page: it is accepted as non-finite, and that
//! one spelling is `pending` until observed. Every integer below is worked out by hand: the value
//! times `10^scale`, rounded up (towards positive infinity).

use super::sample::{NonFinite, SampleError, SampleValue, parse_sample_scaled};
use proptest::prelude::*;

fn value(text: &str, scale: u32) -> Result<SampleValue, SampleError> {
    parse_sample_scaled(text, scale)
}

#[test]
fn whole_and_decimal_values_scale_exactly() {
    // "1" at scale 0 is 1; at scale 3 (cores to millicores) 1 * 1000 = 1000.
    assert_eq!(value("1", 0), Ok(SampleValue::Value(1)));
    assert_eq!(value("1", 3), Ok(SampleValue::Value(1000)));
    // 0.25 cores = 250 millicores, exactly.
    assert_eq!(value("0.25", 3), Ok(SampleValue::Value(250)));
    // 41.2 * 1000 = 41200.
    assert_eq!(value("41.2", 3), Ok(SampleValue::Value(41_200)));
    // 123456789 bytes at scale 0.
    assert_eq!(value("123456789", 0), Ok(SampleValue::Value(123_456_789)));
    assert_eq!(value("0", 3), Ok(SampleValue::Value(0)));
}

#[test]
fn values_round_up_never_down() {
    // 0.0001 cores = 0.1 millicores; rounding up gives 1, never 0 (a sample is never shown as no
    // usage when some was reported).
    assert_eq!(value("0.0001", 3), Ok(SampleValue::Value(1)));
    // 1.0005 * 1000 = 1000.5, up to 1001.
    assert_eq!(value("1.0005", 3), Ok(SampleValue::Value(1001)));
    // 2.5 bytes/s at scale 0: up to 3.
    assert_eq!(value("2.5", 0), Ok(SampleValue::Value(3)));
    // Negative values round towards positive infinity: ceil(-2.5) = -2; ceil(-0.4) = 0.
    assert_eq!(value("-2.5", 0), Ok(SampleValue::Value(-2)));
    assert_eq!(value("-0.4", 0), Ok(SampleValue::Value(0)));
    // -1.5 cores = -1500 millicores exactly.
    assert_eq!(value("-1.5", 3), Ok(SampleValue::Value(-1500)));
}

#[test]
fn exponent_values_from_the_docs_page() {
    // The page's own example, "1e+00", is 1 * 10^0 = 1.
    assert_eq!(value("1e+00", 0), Ok(SampleValue::Value(1)));
    // 1.5e+06 = 1 500 000; at scale 3 that is 1 500 000 000.
    assert_eq!(value("1.5e+06", 0), Ok(SampleValue::Value(1_500_000)));
    assert_eq!(value("1.5e+06", 3), Ok(SampleValue::Value(1_500_000_000)));
    // 2.5e-03 cores = 0.0025 cores = 2.5 millicores, up to 3.
    assert_eq!(value("2.5e-03", 3), Ok(SampleValue::Value(3)));
    // Upper-case E and an unsigned exponent: 3E2 = 300.
    assert_eq!(value("3E2", 0), Ok(SampleValue::Value(300)));
}

#[test]
fn nan_and_the_infinities_are_non_finite_not_numbers() {
    // The page names NaN, Inf and -Inf. "+Inf" is the spelling `pending` above.
    assert_eq!(value("NaN", 3), Ok(SampleValue::NonFinite(NonFinite::NaN)));
    assert_eq!(
        value("Inf", 0),
        Ok(SampleValue::NonFinite(NonFinite::PosInf))
    );
    assert_eq!(
        value("+Inf", 0),
        Ok(SampleValue::NonFinite(NonFinite::PosInf))
    );
    assert_eq!(
        value("-Inf", 0),
        Ok(SampleValue::NonFinite(NonFinite::NegInf))
    );
}

#[test]
fn kubernetes_suffixes_and_junk_are_invalid() {
    // A sample is a plain decimal: the quantity suffixes ("250m", "1Ki", "2k") are not numbers
    // Prometheus writes, so they are refused rather than read as Kubernetes quantities.
    for text in [
        "", "250m", "1Ki", "2k", "nan", "inf", "Infinity", "1 ", " 1", "1.2.3", ".", "e3", "1e",
        "1e+", "--1", "+-1", "0x10", "1_000",
    ] {
        assert_eq!(value(text, 0), Err(SampleError::Invalid), "{text:?}");
    }
}

#[test]
fn values_that_do_not_fit_are_overflow_never_clamped() {
    // i64::MAX is 9223372036854775807; one more does not fit.
    assert_eq!(
        value("9223372036854775807", 0),
        Ok(SampleValue::Value(i64::MAX))
    );
    assert_eq!(value("9223372036854775808", 0), Err(SampleError::Overflow));
    // 1e19 > i64::MAX.
    assert_eq!(value("1e19", 0), Err(SampleError::Overflow));
    // 9.2e15 cores * 1000 = 9.2e18 millicores, below i64::MAX (about 9.223e18), fits;
    // 9.3e15 * 1000 = 9.3e18 is above it and does not.
    assert_eq!(
        value("9.2e15", 3),
        Ok(SampleValue::Value(9_200_000_000_000_000_000))
    );
    assert_eq!(value("9.3e15", 3), Err(SampleError::Overflow));
    // Exponents beyond +-1000 are refused rather than evaluated.
    assert_eq!(value("1e1001", 0), Err(SampleError::Overflow));
}

#[test]
fn tiny_values_and_trailing_zeros() {
    // 1e-300 is positive and far below one unit: up to 1. Its negative is ceil(-1e-300) = 0.
    assert_eq!(value("1e-300", 0), Ok(SampleValue::Value(1)));
    assert_eq!(value("-1e-300", 0), Ok(SampleValue::Value(0)));
    // Trailing zeros in the fraction change nothing: 1.5 with 45 zeros is 1.5, so 1500m.
    let long = format!("1.5{}", "0".repeat(45));
    assert_eq!(value(&long, 3), Ok(SampleValue::Value(1500)));
    // Leading zeros likewise: 0000.5 cores = 500m.
    assert_eq!(value("0000.5", 3), Ok(SampleValue::Value(500)));
}

proptest! {
    /// An integer written plainly reads back as itself times 10^scale.
    #[test]
    fn integers_round_trip(n in -1_000_000_000_i64..1_000_000_000, scale in 0_u32..=3) {
        let expected = n * 10_i64.pow(scale);
        prop_assert_eq!(value(&n.to_string(), scale), Ok(SampleValue::Value(expected)));
    }

    /// `w.f` with `k` fraction digits at scale `s` is `w * 10^s + ceil(f * 10^s / 10^k)` for a
    /// non-negative value: the oracle is built from integer parts only (no floats, A8).
    #[test]
    fn fractions_round_up(
        w in 0_i64..1_000_000,
        (k, f) in (1_u32..=6).prop_flat_map(|k| (Just(k), 0_u64..10_u64.pow(k))),
        s in 0_u32..=3,
    ) {
        let text = format!("{w}.{f:0width$}", width = k as usize);
        let frac = (f * 10_u64.pow(s)).div_ceil(10_u64.pow(k));
        let expected = w * 10_i64.pow(s) + i64::try_from(frac).unwrap_or(i64::MAX);
        prop_assert_eq!(value(&text, s), Ok(SampleValue::Value(expected)));
    }

    /// `m e k` equals `m` followed by `k` zeros.
    #[test]
    fn exponent_is_shifting(m in 0_i64..100_000, k in 0_u32..=8) {
        let shifted = m * 10_i64.pow(k);
        prop_assert_eq!(value(&format!("{m}e+{k:02}"), 0), Ok(SampleValue::Value(shifted)));
    }

    /// Any text at all: never a panic, and every answer is one of the four kinds.
    #[test]
    fn never_panics(text in ".{0,64}", scale in 0_u32..=9) {
        let _ = value(&text, scale);
    }

    /// Reading is monotonic: a larger value never reads as a smaller integer.
    #[test]
    fn monotonic(a in -1_000_000_i64..1_000_000, b in -1_000_000_i64..1_000_000, k in 0_u32..=4) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let text = |n: i64| {
            let sign = if n < 0 { "-" } else { "" };
            let abs = n.unsigned_abs();
            let p = 10_u64.pow(k);
            if k == 0 { format!("{sign}{abs}") } else { format!("{sign}{}.{:0w$}", abs / p, abs % p, w = k as usize) }
        };
        let read = |n: i64| match value(&text(n), 0) {
            Ok(SampleValue::Value(v)) => v,
            other => panic!("{other:?}"),
        };
        prop_assert!(read(lo) <= read(hi));
    }
}
