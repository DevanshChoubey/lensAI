//! Time formatting for the freshness line. Every function takes the time it formats, so tests
//! never read the wall clock (rule E4).

use jiff::{Timestamp, tz::TimeZone};
use std::time::{Duration, SystemTime};

/// Which zone `HH:MM:SS` is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockZone {
    /// The machine's local zone (the app).
    Local,
    /// UTC (tests, so output does not depend on the machine's zone, rule A7).
    Utc,
}

/// `HH:MM:SS` of `time` in `zone`. A time jiff cannot represent (out of range) shows as `--:--:--`
/// rather than a wrong time.
pub fn format_hms(time: SystemTime, zone: ClockZone) -> String {
    format_with(time, zone, "%H:%M:%S", "--:--:--")
}

/// `HH:MM` of `time` in `zone` (chart axes, Wave 16); `--:--` when out of range.
pub fn format_hm(time: SystemTime, zone: ClockZone) -> String {
    format_with(time, zone, "%H:%M", "--:--")
}

/// `1 Dec` of `time` in `zone` (chart axes over days, Wave 16); `--` when out of range.
pub fn format_day(time: SystemTime, zone: ClockZone) -> String {
    format_with(time, zone, "%-d %b", "--")
}

/// `2026-08-09 11:20:04` of `time` in `zone` (an object's own times, Wave 25).
pub fn format_date_time(time: SystemTime, zone: ClockZone) -> String {
    format_with(time, zone, "%Y-%m-%d %H:%M:%S", "unknown")
}

fn format_with(time: SystemTime, zone: ClockZone, pattern: &str, unknown: &str) -> String {
    let Ok(timestamp) = Timestamp::try_from(time) else {
        return unknown.to_owned();
    };
    let tz = match zone {
        ClockZone::Local => TimeZone::system(),
        ClockZone::Utc => TimeZone::UTC,
    };
    timestamp
        .to_zoned_datetime(tz)
        .strftime(pattern)
        .to_string()
}

/// A short span for the line: `42s`, `4 min`, `3 h`, `2 d`. Rounds down; never negative.
pub fn format_span(span: Duration) -> String {
    let secs = span.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{} min", secs / 60)
    } else if secs < 86_400 {
        format!("{} h", secs / 3600)
    } else {
        format!("{} d", secs / 86_400)
    }
}

/// How long ago `then` was at `now`; zero when `then` is in the future (clock adjustments).
pub(super) fn since(now: SystemTime, then: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or(Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    // provenance: derived by hand. 1_000_000_000 s after the epoch is 2001-09-09 01:46:40 UTC.
    #[test]
    fn formats_utc_clock_time() {
        let t = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        assert_eq!(format_hms(t, ClockZone::Utc), "01:46:40");
    }

    // provenance: derived by hand, the same instant as above (Wave 16 chart axes).
    #[test]
    fn formats_utc_hours_minutes_and_day() {
        let t = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        assert_eq!(format_hm(t, ClockZone::Utc), "01:46");
        assert_eq!(format_day(t, ClockZone::Utc), "9 Sep");
    }

    // provenance: derived from the mock's wording ("Stale since 14:02:10 (4 min)") and plain
    // arithmetic: 240 s is 4 min, 59 s stays seconds, 3599 s is 59 min.
    #[test]
    fn spans_round_down_into_the_largest_unit() {
        assert_eq!(format_span(Duration::from_secs(42)), "42s");
        assert_eq!(format_span(Duration::from_secs(59)), "59s");
        assert_eq!(format_span(Duration::from_secs(240)), "4 min");
        assert_eq!(format_span(Duration::from_secs(3599)), "59 min");
        assert_eq!(format_span(Duration::from_secs(3 * 3600 + 5)), "3 h");
        assert_eq!(format_span(Duration::from_hours(48)), "2 d");
    }

    #[test]
    fn a_future_start_counts_as_zero_elapsed() {
        let now = UNIX_EPOCH + Duration::from_secs(10);
        assert_eq!(since(now, now + Duration::from_secs(5)), Duration::ZERO);
        assert_eq!(
            since(now + Duration::from_secs(7), now),
            Duration::from_secs(7)
        );
    }
}

#[cfg(test)]
mod local_zone_check {
    #[test]
    fn local_zone_resolves_without_panicking() {
        // Local output depends on the machine, so only its shape is asserted here.
        let s = super::format_hms(std::time::SystemTime::UNIX_EPOCH, super::ClockZone::Local);
        assert_eq!(s.len(), 8, "{s}");
    }
}
