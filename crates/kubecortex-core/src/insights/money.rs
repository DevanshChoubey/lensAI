//! Money and other decimals from JSON, without floats (rule A8).
//!
//! `OpenCost` writes JSON floats. They are read here from the number's own text (the caller holds
//! it as a `serde_json::value::RawValue`), so `NaN`, an infinity, an exponent too large for any
//! float and a negative figure are each named, not rounded or turned into zero.

use std::fmt;
use thiserror::Error;

/// An amount of US dollars in whole cents. Never negative; there is no float inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cents(u64);

impl Cents {
    /// An amount of `cents`.
    #[must_use]
    pub fn new(cents: u64) -> Self {
        Self(cents)
    }

    /// The cents.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }

    /// The sum, or `None` when it does not fit (a total is never silently wrong).
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// `n` times this amount, or `None` when it does not fit.
    #[must_use]
    pub fn checked_mul(self, n: u64) -> Option<Self> {
        self.0.checked_mul(n).map(Self)
    }

    /// Parses one JSON number (its text) as dollars into cents, rounding half up.
    ///
    /// # Errors
    ///
    /// [`NumberError`] naming why the value is not an amount.
    pub fn from_json_dollars(token: &str) -> Result<Self, NumberError> {
        scaled_from_json(token, 2).map(Self)
    }
}

impl fmt::Display for Cents {
    /// `$1,234.56`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = (self.0 / 100).to_string();
        let mut grouped = String::new();
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        write!(f, "${grouped}.{:02}", self.0 % 100)
    }
}

/// Why a JSON value is not a usable non-negative number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NumberError {
    /// The field is not in the answer, or is `null`.
    #[error("it is missing")]
    Missing,
    /// `NaN`, or an infinity: not a finite number.
    #[error("it is not a finite number")]
    NotFinite,
    /// Less than zero.
    #[error("it is negative")]
    Negative,
    /// Larger than the type holds, or an exponent no real figure has.
    #[error("it is out of range")]
    OutOfRange,
    /// Not a JSON number.
    #[error("it is not a number")]
    Malformed,
}

/// The exponent past which a figure is out of range whatever its digits.
const MAX_EXPONENT: i64 = 1_000;

fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (head, tail) = text.split_at_checked(end)?;
    (!head.is_empty()).then_some((head, tail))
}

/// `token` (the text of one JSON value) as a non-negative number times `10^scale`, rounded half
/// up to an integer, with no float involved: `("12.345", 2)` is `1235`.
///
/// A JSON string `"NaN"` or `"Infinity"` (how some writers spell them), `null` and a missing value
/// are named; a number whose exponent or size does not fit `u64` is [`NumberError::OutOfRange`].
///
/// # Errors
///
/// [`NumberError`].
pub fn scaled_from_json(token: &str, scale: u32) -> Result<u64, NumberError> {
    let text = token.trim();
    if text == "null" || text.is_empty() {
        return Err(NumberError::Missing);
    }
    if let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        let lower = inner.to_ascii_lowercase();
        return match lower.trim_start_matches(['+', '-']) {
            "nan" | "inf" | "infinity" => Err(NumberError::NotFinite),
            _ => Err(NumberError::Malformed),
        };
    }
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (int, mut rest) = digits(rest).ok_or(NumberError::Malformed)?;
    let mut fraction = "";
    if let Some(after) = rest.strip_prefix('.') {
        let (frac, tail) = digits(after).ok_or(NumberError::Malformed)?;
        fraction = frac;
        rest = tail;
    }
    let mut exponent: i64 = 0;
    if let Some(after) = rest.strip_prefix(['e', 'E']) {
        let (sign, after) = match after.strip_prefix('-') {
            Some(a) => (-1_i64, a),
            None => (1_i64, after.strip_prefix('+').unwrap_or(after)),
        };
        let (exp, tail) = digits(after).ok_or(NumberError::Malformed)?;
        rest = tail;
        let magnitude = exp.parse::<i64>().unwrap_or(i64::MAX).min(MAX_EXPONENT + 1);
        exponent = sign * magnitude;
    }
    if !rest.is_empty() {
        return Err(NumberError::Malformed);
    }
    let all = format!("{int}{fraction}");
    let mantissa = all.trim_start_matches('0');
    if mantissa.is_empty() {
        return Ok(0);
    }
    if negative {
        return Err(NumberError::Negative);
    }
    let fraction_len = i64::try_from(fraction.len()).map_err(|_| NumberError::OutOfRange)?;
    let shift = exponent - fraction_len + i64::from(scale);
    if shift > MAX_EXPONENT {
        return Err(NumberError::OutOfRange);
    }
    if shift >= 0 {
        let base = mantissa
            .parse::<u64>()
            .map_err(|_| NumberError::OutOfRange)?;
        let factor = 10_u64
            .checked_pow(u32::try_from(shift).map_err(|_| NumberError::OutOfRange)?)
            .ok_or(NumberError::OutOfRange)?;
        return base.checked_mul(factor).ok_or(NumberError::OutOfRange);
    }
    let drop = usize::try_from(-shift).map_err(|_| NumberError::OutOfRange)?;
    if drop > mantissa.len() {
        return Ok(0);
    }
    let (kept, dropped) = mantissa
        .split_at_checked(mantissa.len() - drop)
        .ok_or(NumberError::Malformed)?;
    let base = if kept.is_empty() {
        0
    } else {
        kept.parse::<u64>().map_err(|_| NumberError::OutOfRange)?
    };
    let round_up = dropped.chars().next().is_some_and(|c| c >= '5');
    if round_up {
        base.checked_add(1).ok_or(NumberError::OutOfRange)
    } else {
        Ok(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dollars_become_cents_by_decimal_digits_rounding_half_up() {
        // derived: cents = dollars x 100 rounded half up. 12.345 x 100 = 1234.5 -> 1235;
        // 0.004 x 100 = 0.4 -> 0; 7 x 100 = 700; 1.5e2 = 150 dollars = 15000 cents;
        // 1234.5e-1 = 123.45 dollars = 12345 cents; 0.005 x 100 = 0.5 -> 1.
        let cents = |t: &str| Cents::from_json_dollars(t).map(Cents::get);
        assert_eq!(cents("12.345"), Ok(1235));
        assert_eq!(cents("0.004"), Ok(0));
        assert_eq!(cents("7"), Ok(700));
        assert_eq!(cents("1.5e2"), Ok(15_000));
        assert_eq!(cents("1234.5e-1"), Ok(12_345));
        assert_eq!(cents("0.005"), Ok(1));
        assert_eq!(cents("0"), Ok(0));
        assert_eq!(cents("-0.0"), Ok(0));
    }

    #[test]
    fn a_value_that_is_not_a_usable_amount_is_named_never_zero() {
        // derived: the plan's Decisions (2026-12-12): "a value that is not finite is Unsupported,
        // never $0.00"; the task adds negative. JSON has no NaN token, so writers use strings or
        // null; an exponent no float holds (1e999) is out of range.
        let cents = |t: &str| Cents::from_json_dollars(t);
        assert_eq!(cents("\"NaN\""), Err(NumberError::NotFinite));
        assert_eq!(cents("\"-Infinity\""), Err(NumberError::NotFinite));
        assert_eq!(cents("null"), Err(NumberError::Missing));
        assert_eq!(cents("-1.25"), Err(NumberError::Negative));
        assert_eq!(cents("1e999"), Err(NumberError::OutOfRange));
        assert_eq!(cents("99999999999999999999"), Err(NumberError::OutOfRange));
        assert_eq!(cents("abc"), Err(NumberError::Malformed));
        assert_eq!(cents("1."), Err(NumberError::Malformed));
        assert_eq!(cents("\"12\""), Err(NumberError::Malformed));
    }

    #[test]
    fn other_scales_give_millicores_and_whole_bytes() {
        // derived: 0.25 cores = 250 millicores (scale 3); 1.5 GiB = 1610612736 bytes (scale 0);
        // 2.5 bytes rounds half up to 3.
        assert_eq!(scaled_from_json("0.25", 3), Ok(250));
        assert_eq!(scaled_from_json("1610612736.0", 0), Ok(1_610_612_736));
        assert_eq!(scaled_from_json("2.5", 0), Ok(3));
    }

    #[test]
    fn cents_display_as_dollars_with_thousands_separators() {
        // derived: 123456789 cents = $1,234,567.89; 5 cents = $0.05; 100000 cents = $1,000.00.
        assert_eq!(Cents::new(123_456_789).to_string(), "$1,234,567.89");
        assert_eq!(Cents::new(5).to_string(), "$0.05");
        assert_eq!(Cents::new(100_000).to_string(), "$1,000.00");
    }
}
