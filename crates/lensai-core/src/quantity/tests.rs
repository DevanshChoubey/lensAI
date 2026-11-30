//! Quantity parsing. Every expected value is worked out by hand in the test (provenance:
//! `derived` from the Kubernetes `Quantity` rules: suffix table, and `MilliValue()` =
//! `ceil(q * 1000)`, `Value()` = `q` rounded up to an integer; read from the apimachinery
//! `resource.Quantity` documentation, 2026-11-29).

use super::*;

#[test]
fn cpu_in_cores_and_millicores() {
    // "250m" = 250 millicores. "1" = 1 core = 1000m. "0.5" = 500m. "1.5" = 1500m. "2k" = 2000
    // cores = 2_000_000m.
    assert_eq!(parse_cpu_millis("250m"), Ok(250));
    assert_eq!(parse_cpu_millis("1"), Ok(1000));
    assert_eq!(parse_cpu_millis("0.5"), Ok(500));
    assert_eq!(parse_cpu_millis("1.5"), Ok(1500));
    assert_eq!(parse_cpu_millis("2k"), Ok(2_000_000));
    assert_eq!(parse_cpu_millis("0"), Ok(0));
}

#[test]
fn cpu_in_nanocores_rounds_up() {
    // metrics-server reports nanocores. 123456789n = 0.123456789 core = 123.456789m; the
    // value is rounded up (ceil), so 124. 1000000n = exactly 1m. 1n = 0.000001m, which rounds
    // up to 1 (a sample is never reported as zero usage).
    assert_eq!(parse_cpu_millis("123456789n"), Ok(124));
    assert_eq!(parse_cpu_millis("1000000n"), Ok(1));
    assert_eq!(parse_cpu_millis("1n"), Ok(1));
    // 1500u = 1.5m, up to 2. 2000u = 2m exactly.
    assert_eq!(parse_cpu_millis("1500u"), Ok(2));
    assert_eq!(parse_cpu_millis("2000u"), Ok(2));
    // 0n is zero, not rounded up.
    assert_eq!(parse_cpu_millis("0n"), Ok(0));
}

#[test]
fn bytes_binary_suffixes() {
    // 1Ki = 2^10 = 1024. 16Gi = 16 * 2^30 = 16 * 1_073_741_824 = 17_179_869_184.
    // 1.5Gi = 3 * 2^29 = 3 * 536_870_912 = 1_610_612_736. 1.5Ki = 1536.
    assert_eq!(parse_bytes("1Ki"), Ok(1024));
    assert_eq!(parse_bytes("16Gi"), Ok(17_179_869_184));
    assert_eq!(parse_bytes("1.5Gi"), Ok(1_610_612_736));
    assert_eq!(parse_bytes("1.5Ki"), Ok(1536));
    // 15Ei = 15 * 2^60 = 17_293_822_569_102_704_640, below 2^64 = 18_446_744_073_709_551_616.
    assert_eq!(parse_bytes("15Ei"), Ok(17_293_822_569_102_704_640));
}

#[test]
fn bytes_decimal_suffixes_and_exponents() {
    // 129M = 129 * 10^6. 129e6 is the same number written with an exponent.
    // A plain integer is itself. "1E" is exa (10^18) but "1E3" is 1 * 10^3.
    assert_eq!(parse_bytes("129M"), Ok(129_000_000));
    assert_eq!(parse_bytes("129e6"), Ok(129_000_000));
    assert_eq!(parse_bytes("128974848"), Ok(128_974_848));
    assert_eq!(parse_bytes("1E"), Ok(1_000_000_000_000_000_000));
    assert_eq!(parse_bytes("1E3"), Ok(1000));
    assert_eq!(parse_bytes("1k"), Ok(1000));
    assert_eq!(parse_bytes("2e-1"), Ok(1)); // 0.2 rounds up to 1
    assert_eq!(parse_bytes("1500e-3"), Ok(2)); // 1.5 rounds up to 2
    // 1m of a byte is 0.001, rounded up to 1.
    assert_eq!(parse_bytes("1m"), Ok(1));
}

#[test]
fn leading_plus_and_bare_points() {
    // "+5" is 5. ".5" is 0.5 and "5." is 5.
    assert_eq!(parse_bytes("+5"), Ok(5));
    assert_eq!(parse_bytes("5."), Ok(5));
    assert_eq!(parse_cpu_millis(".5"), Ok(500));
}

#[test]
fn overflow_is_an_error_not_a_wrapped_number() {
    // 16Ei = 16 * 2^60 = 2^64, one past u64::MAX. 2^64 = 18_446_744_073_709_551_616.
    assert_eq!(parse_bytes("16Ei"), Err(QuantityError::Overflow));
    assert_eq!(
        parse_bytes("18446744073709551616"),
        Err(QuantityError::Overflow)
    );
    // u64::MAX itself fits.
    assert_eq!(parse_bytes("18446744073709551615"), Ok(u64::MAX));
    // 20E = 2 * 10^19 > u64::MAX.
    assert_eq!(parse_bytes("20E"), Err(QuantityError::Overflow));
    // Millicores: 18446744073709552k cores is 1.8e19 * 1000 millicores, too many.
    assert_eq!(
        parse_cpu_millis("18446744073709552k"),
        Err(QuantityError::Overflow)
    );
    // An absurd exponent is refused, and so is a mantissa longer than 128 bits (60 nines is
    // about 10^60, above u128::MAX of about 3.4 * 10^38).
    assert_eq!(parse_bytes("1e99999"), Err(QuantityError::Overflow));
    assert_eq!(parse_bytes("1e100"), Err(QuantityError::Overflow));
    let long = "9".repeat(60);
    assert_eq!(parse_bytes(&long), Err(QuantityError::Overflow));
}

#[test]
fn zero_with_a_huge_exponent_is_still_zero() {
    // 0 * anything = 0.
    assert_eq!(parse_bytes("0e500"), Ok(0));
    assert_eq!(parse_bytes("0Ei"), Ok(0));
}

#[test]
fn a_tiny_positive_value_rounds_up_to_one() {
    // 1e-60 and 1e-500 are positive but far below one unit; rounding up gives 1, never 0.
    assert_eq!(parse_bytes("1e-60"), Ok(1));
    assert_eq!(parse_bytes("1e-500"), Ok(1));
    // Exponents beyond +-1000 are refused rather than evaluated.
    assert_eq!(parse_bytes("1e-1001"), Err(QuantityError::Overflow));
}

#[test]
fn negative_quantities_are_refused() {
    assert_eq!(parse_bytes("-1"), Err(QuantityError::Negative));
    assert_eq!(parse_cpu_millis("-250m"), Err(QuantityError::Negative));
    // Negative zero is zero.
    assert_eq!(parse_bytes("-0"), Ok(0));
}

#[test]
fn malformed_text_is_invalid() {
    for text in [
        "", "Gi", "1x", "1 Gi", "1.2.3", ".", "e3", "1e", "1e+", "1E3.5", "1Kib",
    ] {
        assert!(
            matches!(parse_bytes(text), Err(QuantityError::Invalid(_))),
            "{text:?} should be invalid, got {:?}",
            parse_bytes(text)
        );
    }
}
