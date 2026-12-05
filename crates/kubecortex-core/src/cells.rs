//! The one cell type every generic list draws, and the row of cells (Wave 4). `kubecortex-api` sets
//! every value and every tone; the UI maps a cell to a widget and never compares numbers
//! (rule C5).

use crate::ResourceKind;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// How a cell is coloured. Ordered by declaration: the order [`CellKey`] sorts statuses in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tone {
    /// Healthy.
    Ok,
    /// Needs a look.
    Warn,
    /// Failing.
    Bad,
    /// Neutral or finished (a completed job).
    Idle,
}

/// One table cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cell {
    /// Plain text.
    Text(String),
    /// `have` out of `want`, as in a Ready column. `kubecortex-api` sets the tone.
    Count {
        /// How many are there.
        have: u32,
        /// How many are wanted.
        want: u32,
        /// Colour, decided by the converter.
        tone: Tone,
    },
    /// A status word with its colour.
    Status {
        /// Colour, decided by the converter.
        tone: Tone,
        /// The word shown.
        label: String,
    },
    /// An exact whole number, shown as is and sorted numerically (a count of keys, replicas).
    Number(u64),
    /// A point in time; the UI shows it as an age.
    Time(SystemTime),
    /// A length of time, such as a job's duration.
    Duration(Duration),
    /// The object has no value here (the mock's "none"). Not an error.
    None,
    /// The value could not be worked out, and `reason` says why (for example "no metrics
    /// server"). Never drawn as empty or zero (rule A1).
    Unknown {
        /// Why there is no value.
        reason: String,
    },
}

/// What a column sorts by (see [`Cell::sort_key`]). Ordering is total: the derived order sorts
/// by variant first, in declaration order, so [`CellKey::None`] and [`CellKey::Unknown`] come
/// after every value whatever the column holds; within a variant it sorts by the contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CellKey<'a> {
    /// Text, by bytes (so `"10"` sorts before `"9"`: a number column uses
    /// [`Cell::Number`]).
    Text(&'a str),
    /// A count, by `have` then `want`.
    Count(u32, u32),
    /// A status, by tone (declaration order) then label.
    Status(Tone, &'a str),
    /// A whole number, by value (so 9 sorts before 10).
    Number(u64),
    /// A time, oldest first.
    Time(SystemTime),
    /// A duration, shortest first.
    Duration(Duration),
    /// No value. Sorts after every value.
    None,
    /// No value could be worked out. Sorts last of all.
    Unknown,
}

impl Cell {
    /// The key the screens sort a column by. The only sort the screens use (rule C5); sorts are
    /// stable (rule A7).
    pub fn sort_key(&self) -> CellKey<'_> {
        match self {
            Self::Text(text) => CellKey::Text(text),
            Self::Count { have, want, .. } => CellKey::Count(*have, *want),
            Self::Status { tone, label } => CellKey::Status(*tone, label),
            Self::Number(n) => CellKey::Number(*n),
            Self::Time(at) => CellKey::Time(*at),
            Self::Duration(length) => CellKey::Duration(*length),
            Self::None => CellKey::None,
            Self::Unknown { .. } => CellKey::Unknown,
        }
    }
}

/// One row of a generic list: an object and its cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindRow {
    /// The object's kind. `None` for an instance of a custom resource, whose kind is not one of
    /// the closed [`ResourceKind`]s (the list's `CrdKind` says which).
    pub kind: Option<ResourceKind>,
    /// The object's name.
    pub name: String,
    /// Its namespace; `None` for cluster-scoped kinds.
    pub namespace: Option<String>,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
    /// One cell per column of the list, in column order (`KindList::columns`, or the custom
    /// list's own columns), `Name` and `Namespace` included.
    pub cells: Vec<Cell>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn text(s: &str) -> Cell {
        Cell::Text(s.to_owned())
    }

    #[test]
    fn numbers_sort_by_value_not_by_digits() {
        // provenance: hand derivation: 9 < 10 < 12 as numbers, though the text "10" < "12" < "9".
        let mut cells = [
            Cell::Number(12),
            Cell::Number(9),
            Cell::Number(10),
            Cell::None,
        ];
        cells.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        assert_eq!(
            cells,
            [
                Cell::Number(9),
                Cell::Number(10),
                Cell::Number(12),
                Cell::None
            ]
        );
    }

    #[test]
    fn none_and_unknown_sort_after_every_value() {
        // provenance: derived from the spec (docs/plans/wave-4.md): "total order: None and
        // Unknown last". Order checked pairwise by hand: every value variant < None < Unknown.
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        let values = [
            text("zzz"),
            Cell::Count {
                have: u32::MAX,
                want: u32::MAX,
                tone: Tone::Idle,
            },
            Cell::Status {
                tone: Tone::Idle,
                label: "zzz".to_owned(),
            },
            Cell::Number(u64::MAX),
            Cell::Time(t),
            Cell::Duration(Duration::from_hours(1_000_000)),
        ];
        let none = Cell::None;
        let unknown = Cell::Unknown {
            reason: "a".to_owned(),
        };
        for value in &values {
            assert!(value.sort_key() < none.sort_key(), "{value:?} < None");
            assert!(value.sort_key() < unknown.sort_key(), "{value:?} < Unknown");
        }
        assert!(none.sort_key() < unknown.sort_key());
    }

    #[test]
    fn within_a_variant_cells_sort_by_content() {
        // provenance: derived from the doc of CellKey. Text by bytes: "a" < "b"; "10" < "9"
        // because '1' (0x31) < '9' (0x39). Counts by have then want: 1/2 < 1/3 < 2/2. Statuses
        // by tone then label. Times oldest first. Durations shortest first.
        assert!(text("a").sort_key() < text("b").sort_key());
        assert!(text("10").sort_key() < text("9").sort_key());
        let count = |have, want| Cell::Count {
            have,
            want,
            tone: Tone::Ok,
        };
        assert!(count(1, 2).sort_key() < count(1, 3).sort_key());
        assert!(count(1, 3).sort_key() < count(2, 2).sort_key());
        let status = |tone, label: &str| Cell::Status {
            tone,
            label: label.to_owned(),
        };
        assert!(status(Tone::Ok, "z").sort_key() < status(Tone::Bad, "a").sort_key());
        assert!(status(Tone::Bad, "a").sort_key() < status(Tone::Bad, "b").sort_key());
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        assert!(Cell::Time(t).sort_key() < Cell::Time(t + Duration::from_secs(1)).sort_key());
        assert!(
            Cell::Duration(Duration::from_secs(5)).sort_key()
                < Cell::Duration(Duration::from_secs(6)).sort_key()
        );
    }

    #[test]
    fn the_tone_does_not_change_a_count_sort_position() {
        // provenance: derived from the doc of Cell::sort_key: counts sort by have then want only.
        let a = Cell::Count {
            have: 1,
            want: 2,
            tone: Tone::Bad,
        };
        let b = Cell::Count {
            have: 1,
            want: 2,
            tone: Tone::Ok,
        };
        assert_eq!(a.sort_key(), b.sort_key());
    }

    #[test]
    fn unknown_cells_with_different_reasons_tie() {
        // provenance: derived from CellKey: Unknown carries no payload, so a stable sort keeps
        // their order.
        let a = Cell::Unknown {
            reason: "a".to_owned(),
        };
        let b = Cell::Unknown {
            reason: "b".to_owned(),
        };
        assert_eq!(a.sort_key(), b.sort_key());
    }

    #[test]
    fn a_stable_sort_by_key_puts_missing_values_last() {
        // provenance: derived from the spec: sorting a column [c, None, a, Unknown, b] by
        // sort_key gives [a, b, c, None, Unknown].
        let mut cells = [
            text("c"),
            Cell::None,
            text("a"),
            Cell::Unknown {
                reason: "x".to_owned(),
            },
            text("b"),
        ];
        cells.sort_by(|x, y| x.sort_key().cmp(&y.sort_key()));
        assert_eq!(cells[0], text("a"));
        assert_eq!(cells[1], text("b"));
        assert_eq!(cells[2], text("c"));
        assert_eq!(cells[3], Cell::None);
        assert!(matches!(cells[4], Cell::Unknown { .. }));
    }
}
