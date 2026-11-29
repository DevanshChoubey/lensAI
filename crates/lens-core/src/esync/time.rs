//! The two small parsers the refresh judgement needs: a Go duration (`refreshInterval`) and an
//! RFC 3339 timestamp (`status.refreshTime`). Integer arithmetic only (rule A8); a text that does
//! not parse exactly is an error, never a guess (rule A1).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Parses a Go `time.ParseDuration` string, the form `metav1.Duration` uses on the wire: an
/// optional sign is refused (an interval is never negative), then one or more
/// `<number><unit>` pairs with units `ns`, `us`, `µs`, `ms`, `s`, `m`, `h`. `"0"` is zero.
/// A number may have a fraction (`1.5h`). `None` when the text is not exactly that.
pub fn parse_go_duration(text: &str) -> Option<Duration> {
    if text == "0" {
        return Some(Duration::ZERO);
    }
    if text.is_empty() {
        return None;
    }
    let mut rest = text;
    let mut total: u128 = 0;
    while !rest.is_empty() {
        let digits_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let (number, after) = rest.split_at(digits_end);
        let unit_end = after
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(after.len());
        let (unit, next) = after.split_at(unit_end);
        let unit_nanos: u128 = match unit {
            "ns" => 1,
            "us" | "\u{b5}s" | "\u{3bc}s" => 1_000,
            "ms" => 1_000_000,
            "s" => NANOS_PER_SECOND,
            "m" => 60 * NANOS_PER_SECOND,
            "h" => 3_600 * NANOS_PER_SECOND,
            _ => return None,
        };
        total = total.checked_add(scaled(number, unit_nanos)?)?;
        rest = next;
    }
    let secs = u64::try_from(total / NANOS_PER_SECOND).ok()?;
    let nanos = u32::try_from(total % NANOS_PER_SECOND).ok()?;
    Some(Duration::new(secs, nanos))
}

/// `number` (digits with at most one `.`) times `unit_nanos`, as whole nanoseconds. A fraction
/// that does not end on a whole nanosecond is cut, as Go does.
fn scaled(number: &str, unit_nanos: u128) -> Option<u128> {
    let (whole, fraction) = match number.split_once('.') {
        Some((w, f)) => (w, f),
        None => (number, ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    if !whole
        .bytes()
        .chain(fraction.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole_value: u128 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut nanos = whole_value.checked_mul(unit_nanos)?;
    let mut place = unit_nanos;
    for digit in fraction.bytes() {
        place /= 10;
        if place == 0 {
            break;
        }
        let d = u128::from(digit.checked_sub(b'0')?);
        nanos = nanos.checked_add(d.checked_mul(place)?)?;
    }
    Some(nanos)
}

/// Parses an RFC 3339 timestamp with a `Z` or `+hh:mm` / `-hh:mm` offset, as Kubernetes writes
/// `metav1.Time`. `None` for anything else, a date before 1970, or an impossible date.
pub fn parse_rfc3339(text: &str) -> Option<SystemTime> {
    let bytes = text.as_bytes();
    let field = |from: usize, len: usize| -> Option<u64> {
        let slice = bytes.get(from..from.checked_add(len)?)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(slice).ok()?.parse().ok()
    };
    let punct = |at: usize, want: &[u8]| bytes.get(at).is_some_and(|b| want.contains(b));
    let (year, month, day) = (field(0, 4)?, field(5, 2)?, field(8, 2)?);
    let (hour, minute, second) = (field(11, 2)?, field(14, 2)?, field(17, 2)?);
    if !(punct(4, b"-")
        && punct(7, b"-")
        && punct(10, b"Tt ")
        && punct(13, b":")
        && punct(16, b":"))
    {
        return None;
    }
    if !(1..=12).contains(&month) || day == 0 || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    if day > days_in_month(year, month) {
        return None;
    }
    let mut at = 19;
    if punct(at, b".") {
        at += 1;
        let start = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == start {
            return None;
        }
    }
    let offset_seconds: i64 = if punct(at, b"Zz") && at + 1 == bytes.len() {
        0
    } else if punct(at, b"+-") && at + 6 == bytes.len() && punct(at + 3, b":") {
        let hours = i64::try_from(field(at + 1, 2)?).ok()?;
        let minutes = i64::try_from(field(at + 4, 2)?).ok()?;
        let magnitude = hours
            .checked_mul(3600)?
            .checked_add(minutes.checked_mul(60)?)?;
        if punct(at, b"-") {
            magnitude.checked_neg()?
        } else {
            magnitude
        }
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day)?;
    let local = days
        .checked_mul(86_400)?
        .checked_add(i64::try_from(hour * 3600 + minute * 60 + second).ok()?)?;
    let utc = local.checked_sub(offset_seconds)?;
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(utc).ok()?))
}

fn is_leap(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

/// Days from 1970-01-01 to the civil date (proleptic Gregorian), `None` before 1970.
fn days_from_civil(year: u64, month: u64, day: u64) -> Option<i64> {
    if year < 1970 {
        return None;
    }
    let mut days: u64 = 0;
    for y in 1970..year {
        days = days.checked_add(if is_leap(y) { 366 } else { 365 })?;
    }
    for m in 1..month {
        days = days.checked_add(days_in_month(year, m))?;
    }
    days = days.checked_add(day.checked_sub(1)?)?;
    i64::try_from(days).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(t: SystemTime) -> u64 {
        t.duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    #[test]
    fn go_durations_follow_time_parse_duration() {
        // derived: Go `time.ParseDuration` (pkg.go.dev/time#ParseDuration, read 2026-11-30):
        // "1h" = 3600 s, "1h30m" = 5400 s, "1.5h" = 5400 s, "90s" = 90 s, "0" = 0, "250ms" =
        // 0.25 s. external-secrets.io writes refreshInterval as such a string ("1h" in its
        // docs example).
        assert_eq!(parse_go_duration("1h"), Some(Duration::from_hours(1)));
        assert_eq!(parse_go_duration("1h30m"), Some(Duration::from_mins(90)));
        assert_eq!(parse_go_duration("1.5h"), Some(Duration::from_mins(90)));
        assert_eq!(parse_go_duration("90s"), Some(Duration::from_secs(90)));
        assert_eq!(parse_go_duration("0"), Some(Duration::ZERO));
        assert_eq!(parse_go_duration("250ms"), Some(Duration::from_millis(250)));
    }

    #[test]
    fn go_duration_garbage_is_none() {
        // derived: ParseDuration rejects an empty string, a bare number other than "0", an
        // unknown unit and a sign-less unit. An interval is never negative, so a sign is refused.
        for bad in ["", "5", "h", "1d", "-1h", "1h 30m", "1..5h", "abc"] {
            assert_eq!(parse_go_duration(bad), None, "{bad}");
        }
    }

    #[test]
    fn rfc3339_is_exact_seconds_since_the_epoch() {
        // derived by hand: 1970..2025 is 56 years with 14 leap years (1972..2024) = 20454 days;
        // Jan 1 to Nov 30 2026 = 304 days to Nov 1 plus 29 = 333; 20787 days * 86400 =
        // 1_795_996_800 s.
        assert_eq!(
            secs(parse_rfc3339("2026-11-30T00:00:00Z").unwrap()),
            1_795_996_800
        );
        // an offset of +05:30 means the instant is 19800 s earlier than the same clock face in Z.
        assert_eq!(
            secs(parse_rfc3339("2026-11-30T05:30:00+05:30").unwrap()),
            1_795_996_800
        );
        // fractional seconds are accepted and cut to whole seconds.
        assert_eq!(
            secs(parse_rfc3339("2026-11-30T00:00:01.9Z").unwrap()),
            1_795_996_801
        );
    }

    #[test]
    fn rfc3339_rejects_impossible_and_malformed_text() {
        // derived: RFC 3339 section 5.6 grammar; February has 28 days in 2026 (not a leap year).
        for bad in [
            "",
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-11-30 00:00:00",
            "2026-11-30T24:00:00Z",
            "1969-12-31T23:59:59Z",
            "2026-11-30T00:00:00",
            "2026-11-30T00:00:00+0530",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad}");
        }
    }
}
