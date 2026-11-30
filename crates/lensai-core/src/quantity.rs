//! Exact parsing of Kubernetes resource quantities (rule A8): integers only, no floats.
//!
//! A quantity is a decimal number with an optional suffix: binary SI (`Ki` to `Ei`), decimal SI
//! (`n`, `u`, `m`, none, `k`, `M`, `G`, `T`, `P`, `E`) or a decimal exponent (`e3`, `E-2`). The
//! value is worked out as an exact fraction, then rounded **up** to the unit asked for, which is
//! what the Kubernetes `Quantity` type does: `MilliValue()` is `ceil(q * 1000)` and `Value()` is
//! `q` rounded up to the nearest integer away from zero. A value that does not fit a `u64` is an
//! error, never a wrapped or clamped number.

use thiserror::Error;

pub use sample::{NonFinite, SampleError, SampleValue, parse_sample_scaled};

/// Why a quantity could not be turned into an exact integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum QuantityError {
    /// The text is not a Kubernetes quantity.
    #[error("{0:?} is not a valid resource quantity")]
    Invalid(InvalidQuantity),
    /// The quantity is negative; usage and capacity never are.
    #[error("a negative quantity cannot be a usage or capacity figure")]
    Negative,
    /// The value does not fit an unsigned 64-bit integer in the requested unit.
    #[error("the quantity is too large for an exact 64-bit integer")]
    Overflow,
}

/// What is wrong with the text of a quantity. A separate type so [`QuantityError`] does not
/// carry the (possibly attacker-controlled) text itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidQuantity {
    /// Empty text.
    Empty,
    /// No digits in the number part.
    NoDigits,
    /// A suffix that is not one of the Kubernetes suffixes.
    Suffix,
    /// A decimal exponent with no digits or one beyond what can be handled.
    Exponent,
}

/// Parses a CPU quantity into whole millicores, rounding up (`250m` is 250, `1` is 1000,
/// `123456789n` is 124).
///
/// # Errors
///
/// [`QuantityError`] when the text is not a quantity, is negative or does not fit.
pub fn parse_cpu_millis(text: &str) -> Result<u64, QuantityError> {
    ceil_scaled(text, 3)
}

/// Parses a byte quantity (memory, storage) into whole bytes, rounding up (`16Gi` is
/// 17179869184, `129M` is 129000000, `1m` is 1).
///
/// # Errors
///
/// [`QuantityError`] when the text is not a quantity, is negative or does not fit.
pub fn parse_bytes(text: &str) -> Result<u64, QuantityError> {
    ceil_scaled(text, 0)
}

/// The largest power of ten that fits a `u128`.
const MAX_POW10: u32 = 38;

/// `ceil(value(text) * 10^scale)` as a `u64`.
fn ceil_scaled(text: &str, scale: i32) -> Result<u64, QuantityError> {
    let parsed = Parsed::from_text(text)?;
    let exponent = parsed
        .decimal_exponent
        .checked_add(scale)
        .and_then(|e| e.checked_sub(i32::try_from(parsed.fraction_digits).ok()?))
        .ok_or(QuantityError::Overflow)?;
    let scaled = parsed
        .mantissa
        .checked_mul(1_u128 << parsed.binary_exponent)
        .ok_or(QuantityError::Overflow)?;
    let result = if exponent >= 0 {
        let power = pow10(exponent.unsigned_abs());
        match (scaled, power) {
            (0, _) => 0,
            (_, None) => return Err(QuantityError::Overflow),
            (n, Some(p)) => n.checked_mul(p).ok_or(QuantityError::Overflow)?,
        }
    } else {
        match pow10(exponent.unsigned_abs()) {
            Some(divisor) => scaled.div_ceil(divisor),
            // The divisor exceeds every u128, so any positive value rounds up to 1.
            None => u128::from(scaled > 0),
        }
    };
    u64::try_from(result).map_err(|_| QuantityError::Overflow)
}

fn pow10(exponent: u32) -> Option<u128> {
    (exponent <= MAX_POW10).then(|| 10_u128.pow(exponent))
}

/// A quantity split into `mantissa * 10^(decimal_exponent - fraction_digits) * 2^binary_exponent`.
struct Parsed {
    mantissa: u128,
    fraction_digits: u32,
    decimal_exponent: i32,
    binary_exponent: u32,
}

impl Parsed {
    fn from_text(text: &str) -> Result<Self, QuantityError> {
        if text.is_empty() {
            return Err(QuantityError::Invalid(InvalidQuantity::Empty));
        }
        let (negative, unsigned) = if let Some(rest) = text.strip_prefix('-') {
            (true, rest)
        } else {
            (false, text.strip_prefix('+').unwrap_or(text))
        };
        let number_end = unsigned
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(unsigned.len());
        let (number, suffix) = unsigned.split_at(number_end);
        let (mantissa, fraction_digits) = parse_number(number)?;
        if negative && mantissa != 0 {
            return Err(QuantityError::Negative);
        }
        let (decimal_exponent, binary_exponent) = parse_suffix(suffix)?;
        Ok(Self {
            mantissa,
            fraction_digits,
            decimal_exponent,
            binary_exponent,
        })
    }
}

/// Digits with at most one point: the integer made of all digits, and how many follow the point.
fn parse_number(number: &str) -> Result<(u128, u32), QuantityError> {
    let (whole, fraction) = match number.split_once('.') {
        Some((w, f)) => (w, f),
        None => (number, ""),
    };
    if (whole.is_empty() && fraction.is_empty()) || fraction.contains('.') {
        return Err(QuantityError::Invalid(InvalidQuantity::NoDigits));
    }
    let mut mantissa: u128 = 0;
    for digit in whole.chars().chain(fraction.chars()) {
        let value = digit
            .to_digit(10)
            .ok_or(QuantityError::Invalid(InvalidQuantity::NoDigits))?;
        mantissa = mantissa
            .checked_mul(10)
            .and_then(|m| m.checked_add(u128::from(value)))
            .ok_or(QuantityError::Overflow)?;
    }
    let fraction_digits = u32::try_from(fraction.len()).map_err(|_| QuantityError::Overflow)?;
    Ok((mantissa, fraction_digits))
}

/// The decimal exponent and the binary exponent a suffix stands for.
fn parse_suffix(suffix: &str) -> Result<(i32, u32), QuantityError> {
    let bad = QuantityError::Invalid(InvalidQuantity::Suffix);
    let decimal = |e: i32| Ok((e, 0));
    let binary = |k: u32| Ok((0, 10 * k));
    match suffix {
        "" => decimal(0),
        "n" => decimal(-9),
        "u" => decimal(-6),
        "m" => decimal(-3),
        "k" => decimal(3),
        "M" => decimal(6),
        "G" => decimal(9),
        "T" => decimal(12),
        "P" => decimal(15),
        // A bare `E` is exa; `E3` and `e3` are exponents.
        "E" => decimal(18),
        "Ki" => binary(1),
        "Mi" => binary(2),
        "Gi" => binary(3),
        "Ti" => binary(4),
        "Pi" => binary(5),
        "Ei" => binary(6),
        other => match other.strip_prefix(['e', 'E']) {
            Some(exponent) => parse_exponent(exponent).map(|e| (e, 0)),
            None => Err(bad),
        },
    }
}

fn parse_exponent(text: &str) -> Result<i32, QuantityError> {
    let bad = QuantityError::Invalid(InvalidQuantity::Exponent);
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad);
    }
    let value: i32 = text.parse().map_err(|_| bad)?;
    // Beyond this no 64-bit result is possible, whatever the mantissa.
    if value.unsigned_abs() > 1_000 {
        return Err(QuantityError::Overflow);
    }
    Ok(value)
}

mod sample;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sample_tests;
