//! How a metric value is shown (Wave 17): the unit and rounding direction per query.
//!
//! Owner decision 25: GiB are shown with tenths; a used amount rounds up and a free, available
//! or capacity amount rounds down, so a figure never shows more room than there is. Integers
//! only (rule A8): tenths are computed as whole numbers and the decimal point is placed by text.

use serde::{Deserialize, Serialize};

const KIB: i128 = 1024;
const MIB: i128 = 1024 * 1024;
const GIB: i128 = 1024 * 1024 * 1024;

/// A shown unit with its rounding direction (closed, rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShownUnit {
    /// Millicores as is: `205m`.
    Millicores,
    /// Bytes as whole MiB, rounded up (a used amount): `322 MiB`.
    MibUp,
    /// Bytes as whole MiB, rounded down (an available amount).
    MibDown,
    /// Bytes as GiB with tenths, rounded up (a used amount): `14.6 GiB`.
    GibTenthsUp,
    /// Bytes as GiB with tenths, rounded down (a free or capacity amount).
    GibTenthsDown,
    /// Bytes per second as whole KiB/s, rounded up: `419 KiB/s`.
    KibPerSecond,
    /// A count as is.
    Count,
    /// Thousandths of a request per second as `12.4/s`, whole from 10 on (Wave 38), rounded up so
    /// a request rate is never shown as nothing.
    PerSecond,
    /// Parts per million as a percentage, `0.4%`, whole from 10% on, rounded up so a share above
    /// zero is never shown as `0%` (Wave 38).
    Percent,
    /// Milliseconds as `38 ms`, and seconds with tenths from 1000 ms on: `1.9 s`, rounded up.
    Latency,
}

impl ShownUnit {
    /// The number alone, without the unit (`14.6`, `419`, `205m` keeps its `m`).
    #[must_use]
    pub fn figure(self, value: i64) -> String {
        let v = i128::from(value);
        match self {
            Self::Millicores => format!("{value}m"),
            Self::MibUp => ceil_div(v, MIB).to_string(),
            Self::MibDown => floor_div(v, MIB).to_string(),
            Self::GibTenthsUp => tenths(ceil_div(v.saturating_mul(10), GIB)),
            Self::GibTenthsDown => tenths(floor_div(v.saturating_mul(10), GIB)),
            Self::KibPerSecond => ceil_div(v, KIB).to_string(),
            Self::Count => value.to_string(),
            Self::PerSecond => {
                let t = ceil_div(v, 100);
                if t >= 1000 {
                    format!("{}/s", ceil_div(v, 1000))
                } else {
                    format!("{}/s", tenths_or_whole(t))
                }
            }
            Self::Percent => {
                let t = ceil_div(v, 1000);
                if t >= 100 {
                    format!("{}%", ceil_div(v, 10_000))
                } else {
                    format!("{}%", tenths_or_whole(t))
                }
            }
            Self::Latency => {
                if v < 1000 {
                    format!("{value} ms")
                } else {
                    format!("{} s", tenths_or_whole(ceil_div(v, 100)))
                }
            }
        }
    }

    /// The unit's name as shown after a figure, or `None` when the figure carries it (`m`) or
    /// there is none (a count).
    #[must_use]
    pub fn suffix(self) -> Option<&'static str> {
        match self {
            Self::Millicores | Self::Count | Self::PerSecond | Self::Percent | Self::Latency => {
                None
            }
            Self::MibUp | Self::MibDown => Some("MiB"),
            Self::GibTenthsUp | Self::GibTenthsDown => Some("GiB"),
            Self::KibPerSecond => Some("KiB/s"),
        }
    }

    /// The value with its unit: `205m`, `322 MiB`, `14.6 GiB`, `419 KiB/s`, `52`.
    #[must_use]
    pub fn format(self, value: i64) -> String {
        match self.suffix() {
            Some(suffix) => format!("{} {suffix}", self.figure(value)),
            None => self.figure(value),
        }
    }

    /// The size, in the value's own unit, of one step of what is shown (a MiB, a tenth of a GiB,
    /// a KiB/s), for choosing axis ticks that land on shown figures.
    #[must_use]
    pub fn grain(self) -> i64 {
        match self {
            Self::Millicores | Self::Count | Self::PerSecond | Self::Percent | Self::Latency => 1,
            Self::MibUp | Self::MibDown => 1024 * 1024,
            // A tenth of a GiB is not a whole number of bytes; ticks use whole GiB steps.
            Self::GibTenthsUp | Self::GibTenthsDown => 1024 * 1024 * 1024,
            Self::KibPerSecond => 1024,
        }
    }
}

fn floor_div(a: i128, b: i128) -> i128 {
    a.div_euclid(b)
}

fn ceil_div(a: i128, b: i128) -> i128 {
    let q = a.div_euclid(b);
    if a.rem_euclid(b) > 0 {
        q.saturating_add(1)
    } else {
        q
    }
}

/// Whole tenths as `14.6` (or `-0.3`).
fn tenths(t: i128) -> String {
    let sign = if t < 0 { "-" } else { "" };
    let a = t.unsigned_abs();
    format!("{sign}{}.{}", a / 10, a % 10)
}

/// Whole tenths as `12.4`, or `61` when there is no tenth (a traffic figure never ends in `.0`).
fn tenths_or_whole(t: i128) -> String {
    if t % 10 == 0 {
        (t / 10).to_string()
    } else {
        tenths(t)
    }
}

#[cfg(test)]
mod tests {
    use super::ShownUnit;

    const GIB: i64 = 1024 * 1024 * 1024;

    #[test]
    fn gib_tenths_round_up_for_used_and_down_for_free() {
        // Derived: 14.6 GiB is 14.6 * 2^30 = 15_676_630_630.4 bytes. Take 15_676_630_631, just
        // above it: 15_676_630_631 * 10 / 2^30 = 146.000000005..., so rounding up gives 147
        // tenths ("14.7") and rounding down gives 146 ("14.6").
        let just_above = 15_676_630_631;
        assert_eq!(ShownUnit::GibTenthsUp.format(just_above), "14.7 GiB");
        assert_eq!(ShownUnit::GibTenthsDown.format(just_above), "14.6 GiB");
        // Exactly 20 GiB = 21_474_836_480 bytes: 200 tenths either way.
        assert_eq!(ShownUnit::GibTenthsUp.format(20 * GIB), "20.0 GiB");
        assert_eq!(ShownUnit::GibTenthsDown.format(20 * GIB), "20.0 GiB");
        // One byte under 20 GiB: 199.99999999 tenths -> down "19.9", up "20.0".
        assert_eq!(ShownUnit::GibTenthsDown.format(20 * GIB - 1), "19.9 GiB");
        assert_eq!(ShownUnit::GibTenthsUp.format(20 * GIB - 1), "20.0 GiB");
        assert_eq!(ShownUnit::GibTenthsUp.format(0), "0.0 GiB");
    }

    #[test]
    fn mib_rounds_by_direction_and_kib_per_second_rounds_up() {
        // Derived: 1 MiB + 1 byte = 1_048_577 bytes -> up 2, down 1.
        assert_eq!(ShownUnit::MibUp.format(1_048_577), "2 MiB");
        assert_eq!(ShownUnit::MibDown.format(1_048_577), "1 MiB");
        // 419 KiB/s = 429_056 B/s exactly; one more byte rounds up to 420.
        assert_eq!(ShownUnit::KibPerSecond.format(429_056), "419 KiB/s");
        assert_eq!(ShownUnit::KibPerSecond.figure(429_057), "420");
        assert_eq!(ShownUnit::Millicores.format(205), "205m");
        assert_eq!(ShownUnit::Count.format(52), "52");
    }

    #[test]
    fn traffic_figures_round_up_and_never_show_a_nonzero_value_as_zero() {
        // Derived: PerSecond takes thousandths. 12_400 -> 124 tenths -> "12.4/s"; 12_401 rounds
        // up to 125 tenths -> "12.5/s"; 1 milli/s (0.001/s) is above zero -> "0.1/s"; from 100/s
        // whole, rounded up: 182_000 -> "182/s", 182_001 -> "183/s"; 99_950 -> tenths 1000 is
        // 100.0/s, shown whole "100/s".
        assert_eq!(ShownUnit::PerSecond.format(12_400), "12.4/s");
        assert_eq!(ShownUnit::PerSecond.format(12_401), "12.5/s");
        assert_eq!(ShownUnit::PerSecond.format(1), "0.1/s");
        assert_eq!(ShownUnit::PerSecond.format(0), "0/s");
        // No ".0": 61_000 is "61/s", 3_100 is "3.1/s".
        assert_eq!(ShownUnit::PerSecond.format(61_000), "61/s");
        assert_eq!(ShownUnit::PerSecond.format(3_100), "3.1/s");
        assert_eq!(ShownUnit::PerSecond.format(182_000), "182/s");
        assert_eq!(ShownUnit::PerSecond.format(182_001), "183/s");
        assert_eq!(ShownUnit::PerSecond.format(99_950), "100/s");
        // Percent takes parts per million. 4_000 ppm = 0.4% -> "0.4%"; 1 ppm is above zero ->
        // "0.1%"; 0 -> "0%"; 110_000 ppm = 11% -> "11%"; 99_999 ppm rounds up to 100 tenths = "10%".
        assert_eq!(ShownUnit::Percent.format(4_000), "0.4%");
        assert_eq!(ShownUnit::Percent.format(1), "0.1%");
        assert_eq!(ShownUnit::Percent.format(0), "0%");
        assert_eq!(ShownUnit::Percent.format(110_000), "11%");
        // 20_000 ppm is exactly 2.0%: "2%". 12_000 is 1.2%.
        assert_eq!(ShownUnit::Percent.format(20_000), "2%");
        assert_eq!(ShownUnit::Percent.format(12_000), "1.2%");
        assert_eq!(ShownUnit::Percent.format(99_999), "10%");
        // Latency takes milliseconds: below a second as is, from 1000 ms seconds with tenths up.
        assert_eq!(ShownUnit::Latency.format(640), "640 ms");
        assert_eq!(ShownUnit::Latency.format(999), "999 ms");
        assert_eq!(ShownUnit::Latency.format(1_000), "1 s");
        assert_eq!(ShownUnit::Latency.format(1_901), "2 s");
        assert_eq!(ShownUnit::Latency.format(1_900), "1.9 s");
        assert_eq!(ShownUnit::Latency.format(2_100), "2.1 s");
    }

    #[test]
    fn negative_values_keep_their_rounding_direction() {
        // Derived: -1 byte as GiB tenths: -10 / 2^30 lies in (-1, 0); floor is -1 ("-0.1"),
        // ceil is 0 ("0.0").
        assert_eq!(ShownUnit::GibTenthsDown.figure(-1), "-0.1");
        assert_eq!(ShownUnit::GibTenthsUp.figure(-1), "0.0");
    }
}
