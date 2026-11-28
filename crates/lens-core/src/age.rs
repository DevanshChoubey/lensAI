//! Resource ages as `kubectl get` prints them.
//!
//! A port of `HumanDuration` from k8s.io/apimachinery `pkg/util/duration/duration.go`, so the age
//! column matches what the user sees in kubectl. Whole-number arithmetic only (rule A8).

use std::time::{Duration, SystemTime};

const MINUTE: u64 = 60;
const HOUR: u64 = 3600;
const DAY_HOURS: u64 = 24;
const YEAR_DAYS: u64 = 365;

/// A non-negative duration as kubectl's `HumanDuration` prints it, for example `45s`, `3m20s`,
/// `5h10m`, `2d4h`, `3y40d`. Sub-second parts are dropped, as in Go's integer division.
pub fn human_age(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 2 * MINUTE {
        return format!("{secs}s");
    }
    let minutes = secs / MINUTE;
    if minutes < 10 {
        let s = secs % MINUTE;
        return if s == 0 {
            format!("{minutes}m")
        } else {
            format!("{minutes}m{s}s")
        };
    }
    if minutes < 3 * 60 {
        return format!("{minutes}m");
    }
    let hours = secs / HOUR;
    if hours < 8 {
        let m = minutes % 60;
        return if m == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h{m}m")
        };
    }
    if hours < 48 {
        return format!("{hours}h");
    }
    let days = hours / DAY_HOURS;
    if hours < DAY_HOURS * 8 {
        let h = hours % DAY_HOURS;
        return if h == 0 {
            format!("{days}d")
        } else {
            format!("{days}d{h}h")
        };
    }
    if days < YEAR_DAYS * 2 {
        return format!("{days}d");
    }
    let years = days / YEAR_DAYS;
    if days < YEAR_DAYS * 8 {
        let dy = days % YEAR_DAYS;
        return if dy == 0 {
            format!("{years}y")
        } else {
            format!("{years}y{dy}d")
        };
    }
    format!("{years}y")
}

/// The age of something created at `created`, seen at `now`.
///
/// A creation time in the future follows kubectl: within two whole seconds (clock skew) it is
/// `0s`, beyond that `<invalid>`.
pub fn age_since(created: SystemTime, now: SystemTime) -> String {
    match now.duration_since(created) {
        Ok(d) => human_age(d),
        Err(ahead) => {
            // Go truncates toward zero: a skew of 1.999s is -1 whole second, which is "0s".
            if ahead.duration().as_secs() < 2 {
                "0s".to_owned()
            } else {
                "<invalid>".to_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    const S: u64 = 1;
    const M: u64 = 60;
    const H: u64 = 3600;
    const D: u64 = 86_400;
    const Y: u64 = 365 * D;

    fn age(secs: u64) -> String {
        human_age(Duration::from_secs(secs))
    }

    #[test]
    fn seconds_up_to_just_under_two_minutes() {
        // provenance: derived from
        // https://raw.githubusercontent.com/kubernetes/apimachinery/master/pkg/util/duration/duration.go
        // (read 2026-11-29): `seconds < 60*2` prints "%ds", so 119s stays seconds and 120s is
        // the first value to use the minutes branch.
        assert_eq!(age(0), "0s");
        assert_eq!(age(59), "59s");
        assert_eq!(age(119 * S), "119s");
        assert_eq!(age(2 * M), "2m");
    }

    #[test]
    fn minutes_and_seconds_under_ten_minutes() {
        // provenance: derived from duration.go (read 2026-11-29): minutes < 10 prints "%dm%ds"
        // with s = seconds % 60, and plain "%dm" when s == 0.
        assert_eq!(age(2 * M + 1), "2m1s");
        assert_eq!(age(3 * M + 20), "3m20s");
        assert_eq!(age(9 * M + 59), "9m59s");
        assert_eq!(age(5 * M), "5m");
    }

    #[test]
    fn minutes_only_under_three_hours() {
        // provenance: derived from duration.go (read 2026-11-29): 10 <= minutes < 180 prints
        // "%dm" and drops seconds; 9m59s -> 10m boundary is at 600s.
        assert_eq!(age(10 * M), "10m");
        assert_eq!(age(10 * M + 59), "10m");
        assert_eq!(age(179 * M + 59), "179m");
    }

    #[test]
    fn hours_and_minutes_under_eight_hours() {
        // provenance: derived from duration.go (read 2026-11-29): minutes >= 180 moves to the
        // hours branch; hours < 8 prints "%dh%dm", or "%dh" when minutes % 60 == 0.
        assert_eq!(age(3 * H), "3h");
        assert_eq!(age(3 * H + 1), "3h");
        assert_eq!(age(5 * H + 10 * M), "5h10m");
        assert_eq!(age(7 * H + 59 * M + 59), "7h59m");
    }

    #[test]
    fn hours_only_under_two_days() {
        // provenance: derived from duration.go (read 2026-11-29): 8 <= hours < 48 prints "%dh".
        assert_eq!(age(8 * H), "8h");
        assert_eq!(age(8 * H + 59 * M), "8h");
        assert_eq!(age(47 * H + 59 * M + 59), "47h");
    }

    #[test]
    fn days_and_hours_under_eight_days() {
        // provenance: derived from duration.go (read 2026-11-29): 48 <= hours < 192 prints
        // "%dd%dh" with h = hours % 24, or "%dd" when h == 0.
        assert_eq!(age(2 * D), "2d");
        assert_eq!(age(2 * D + 4 * H), "2d4h");
        assert_eq!(age(7 * D + 23 * H + 59 * M), "7d23h");
    }

    #[test]
    fn days_only_under_two_years() {
        // provenance: derived from duration.go (read 2026-11-29): 192h <= d < 24*365*2 hours
        // prints "%dd" (hours/24) with no hour part.
        assert_eq!(age(8 * D), "8d");
        assert_eq!(age(8 * D + 23 * H), "8d");
        assert_eq!(age(730 * D - 1), "729d");
    }

    #[test]
    fn years_and_days_under_eight_years() {
        // provenance: derived from duration.go (read 2026-11-29): 730 days is the first value
        // in the "%dy%dd" branch; dy = days % 365, plain "%dy" when 0; a year is 365 days.
        assert_eq!(age(2 * Y), "2y");
        assert_eq!(age(2 * Y + D), "2y1d");
        assert_eq!(age(3 * Y + 40 * D), "3y40d");
        assert_eq!(age(8 * Y - 1), "7y364d");
    }

    #[test]
    fn years_only_from_eight_years() {
        // provenance: derived from duration.go (read 2026-11-29): hours >= 24*365*8 prints
        // "%dy" and drops the days.
        assert_eq!(age(8 * Y), "8y");
        assert_eq!(age(8 * Y + 200 * D), "8y");
        assert_eq!(age(20 * Y + 5 * D), "20y");
    }

    #[test]
    fn sub_second_parts_are_dropped() {
        // provenance: derived from duration.go (read 2026-11-29): all branches use integer
        // division of the duration, so 1.9s is 1 whole second.
        assert_eq!(human_age(Duration::from_millis(1_900)), "1s");
        assert_eq!(human_age(Duration::from_millis(119_999)), "119s");
    }

    #[test]
    fn creation_in_the_future() {
        // provenance: derived from duration.go (read 2026-11-29): `int(d.Seconds()) < -1` is
        // "<invalid>", `< 0` is "0s". Go truncates toward zero, so -1.999s is -1 -> "0s" and
        // -2s is the first "<invalid>". Fictional epoch offsets only.
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let ahead = |ms| now + Duration::from_millis(ms);
        assert_eq!(age_since(ahead(1), now), "0s");
        assert_eq!(age_since(ahead(1_999), now), "0s");
        assert_eq!(age_since(ahead(2_000), now), "<invalid>");
        assert_eq!(age_since(ahead(3_600_000), now), "<invalid>");
    }

    #[test]
    fn age_since_past_and_equal() {
        // provenance: derived from duration.go (read 2026-11-29): now - created is passed to
        // HumanDuration unchanged; equal times are 0s.
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert_eq!(age_since(now, now), "0s");
        assert_eq!(age_since(now - Duration::from_secs(200), now), "3m20s");
    }
}
