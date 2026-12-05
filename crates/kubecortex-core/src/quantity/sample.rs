//! Prometheus sample values read exactly (Wave 16, rule A8).
//!
//! Prometheus sends every sample as a quoted decimal string (`"41.2"`, `"1e+00"`) because JSON
//! cannot carry `NaN` or the infinities. This reads that string as an exact fraction and returns
//! `value * 10^scale` rounded **up** (towards positive infinity), as the quantity parser does, with
//! no floating point anywhere. `NaN`, `Inf`, `+Inf` and `-Inf` are reported as [`NonFinite`], never
//! as a number. Kubernetes quantity suffixes (`250m`, `1Ki`) are refused: a sample is a plain decimal.

use thiserror::Error;

/// A sample that is not a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NonFinite {
    /// Not a number.
    NaN,
    /// Positive infinity.
    PosInf,
    /// Negative infinity.
    NegInf,
}

/// A sample read as an integer in the unit asked for, or a non-finite marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleValue {
    /// The value times `10^scale`, rounded up.
    Value(i64),
    /// `NaN` or an infinity.
    NonFinite(NonFinite),
}

/// Why a sample could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SampleError {
    /// Not a decimal number.
    #[error("not a decimal sample value")]
    Invalid,
    /// Does not fit a 64-bit integer in the unit asked for.
    #[error("the sample value is too large for an exact 64-bit integer")]
    Overflow,
}

/// Reads a Prometheus sample value as `ceil(value * 10^scale)`: scale 3 turns cores into
/// millicores, scale 0 keeps bytes or counts. Accepted text: an optional sign, digits with at most
/// one point, and an optional exponent (`e` or `E`, optional sign, digits).
///
/// # Errors
///
/// [`SampleError::Invalid`] for text that is not such a number (and not `NaN` or an infinity);
/// [`SampleError::Overflow`] when the result does not fit an `i64`, the exponent is beyond
/// +-1000, or the significant digits do not fit 38 decimal digits.
pub fn parse_sample_scaled(text: &str, scale: u32) -> Result<SampleValue, SampleError> {
    match text {
        "NaN" => return Ok(SampleValue::NonFinite(NonFinite::NaN)),
        "Inf" | "+Inf" => return Ok(SampleValue::NonFinite(NonFinite::PosInf)),
        "-Inf" => return Ok(SampleValue::NonFinite(NonFinite::NegInf)),
        _ => {}
    }
    let (negative, unsigned) = match text.as_bytes().first() {
        Some(b'-') => (true, text.get(1..).unwrap_or("")),
        Some(b'+') => (false, text.get(1..).unwrap_or("")),
        _ => (false, text),
    };
    let (number, exponent) = match unsigned.find(['e', 'E']) {
        Some(at) => (
            unsigned.get(..at).unwrap_or(""),
            Some(unsigned.get(at + 1..).unwrap_or("")),
        ),
        None => (unsigned, None),
    };
    if !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(SampleError::Invalid);
    }
    // Trailing zeros of a fraction add nothing; dropping them keeps a long "1.5000..." readable.
    let number = if number.contains('.') {
        number.trim_end_matches('0')
    } else {
        number
    };
    let (mantissa, fraction_digits) = super::parse_number(number).map_err(map_error)?;
    let decimal_exponent = match exponent {
        Some(text) => super::parse_exponent(text).map_err(map_error)?,
        None => 0,
    };
    let shift = i64::from(decimal_exponent) + i64::from(scale) - i64::from(fraction_digits);
    let magnitude = scale_magnitude(mantissa, shift, negative)?;
    let signed = if negative {
        i128::try_from(magnitude)
            .map(|m| -m)
            .map_err(|_| SampleError::Overflow)?
    } else {
        i128::try_from(magnitude).map_err(|_| SampleError::Overflow)?
    };
    i64::try_from(signed)
        .map(SampleValue::Value)
        .map_err(|_| SampleError::Overflow)
}

/// `mantissa * 10^shift`, rounded away from zero for a positive value and towards zero for a
/// negative one, so the signed result is always rounded up.
fn scale_magnitude(mantissa: u128, shift: i64, negative: bool) -> Result<u128, SampleError> {
    if mantissa == 0 {
        return Ok(0);
    }
    let power = u32::try_from(shift.unsigned_abs()).map_err(|_| SampleError::Overflow)?;
    if shift >= 0 {
        return super::pow10(power)
            .and_then(|p| mantissa.checked_mul(p))
            .ok_or(SampleError::Overflow);
    }
    Ok(match (super::pow10(power), negative) {
        (Some(divisor), false) => mantissa.div_ceil(divisor),
        (Some(divisor), true) => mantissa / divisor,
        // The divisor exceeds every u128: a positive value rounds up to 1, a negative one to 0.
        (None, false) => 1,
        (None, true) => 0,
    })
}

fn map_error(error: super::QuantityError) -> SampleError {
    match error {
        super::QuantityError::Overflow => SampleError::Overflow,
        super::QuantityError::Invalid(_) | super::QuantityError::Negative => SampleError::Invalid,
    }
}
