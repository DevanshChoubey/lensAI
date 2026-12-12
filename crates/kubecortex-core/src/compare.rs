//! Compare (Wave 40): two objects of one kind, lined up field by field.
//!
//! This module is pure. It decides which pairs may be compared before anything is read
//! ([`check_pair`]), which fields are managed or noisy ([`is_noisy`]), and how two lists of lines
//! line up ([`align`]). A Secret is never lined up: [`SecretComparison`] holds key names, sizes in
//! bytes and a verdict per key, worked out where the values were read and never carrying one
//! (rule D7).

use crate::{ObjectRef, ResourceKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The kinds Compare handles.
pub const COMPARABLE: [ResourceKind; 5] = [
    ResourceKind::Deployment,
    ResourceKind::Pod,
    ResourceKind::Service,
    ResourceKind::ConfigMap,
    ResourceKind::Secret,
];

/// Why two objects are not compared. Nothing is read for a refused pair.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompareRefusal {
    /// The kinds differ, so their fields would not line up.
    #[error(
        "{a} {a_name} and {b} {b_name} have different fields, so lining them up would show noise, not differences"
    )]
    DifferentKinds {
        /// Kind of A.
        a: ResourceKind,
        /// Name of A.
        a_name: String,
        /// Kind of B.
        b: ResourceKind,
        /// Name of B.
        b_name: String,
    },
    /// Both sides are the same object.
    #[error("{kind} {name} is on both sides")]
    SameObject {
        /// The kind.
        kind: ResourceKind,
        /// The name.
        name: String,
    },
    /// Compare does not handle this kind.
    #[error("Compare does not handle {kind}")]
    KindNotComparable {
        /// The kind.
        kind: ResourceKind,
    },
}

/// Whether `a` and `b` may be compared. Reads nothing.
///
/// # Errors
///
/// [`CompareRefusal`] naming why not: different kinds, the same object, or a kind Compare does
/// not handle.
pub fn check_pair(a: &ObjectRef, b: &ObjectRef) -> Result<(), CompareRefusal> {
    if a.kind != b.kind {
        return Err(CompareRefusal::DifferentKinds {
            a: a.kind,
            a_name: a.name.clone(),
            b: b.kind,
            b_name: b.name.clone(),
        });
    }
    if !COMPARABLE.contains(&a.kind) {
        return Err(CompareRefusal::KindNotComparable { kind: a.kind });
    }
    if a == b {
        return Err(CompareRefusal::SameObject {
            kind: a.kind,
            name: a.name.clone(),
        });
    }
    Ok(())
}

/// The fields hidden until "Show managed and noisy fields": they differ between any two objects
/// and say little about intent.
pub const NOISY_FIELDS: [&str; 5] = [
    "status",
    "metadata.managedFields",
    "metadata.resourceVersion",
    "metadata.uid",
    "metadata.creationTimestamp",
];

/// Whether the field at `path` (dots for maps, `[name]` or `[index]` for lists) is managed or
/// noisy: it is one of [`NOISY_FIELDS`] or lies under one.
#[must_use]
pub fn is_noisy(path: &str) -> bool {
    NOISY_FIELDS.iter().any(|f| {
        path.strip_prefix(f)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
    })
}

/// One line of an object's YAML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareLine {
    /// Where the line is: what the two sides are lined up on.
    pub path: String,
    /// The line as drawn, with its indentation.
    pub text: String,
}

/// How a row stands between the two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowState {
    /// The same line on both sides.
    Same,
    /// The path is on both sides with different text.
    Changed,
    /// Only on side A.
    Removed,
    /// Only on side B.
    Added,
}

/// One row of the side-by-side view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlignedRow {
    /// The line on side A, if it has one here.
    pub a: Option<CompareLine>,
    /// The line on side B, if it has one here.
    pub b: Option<CompareLine>,
    /// How the sides stand.
    pub state: RowState,
    /// Whether the field is managed or noisy.
    pub noisy: bool,
}

/// Lines two sides up on their paths. Rows follow A's order; a line only B has goes right after
/// the row of the nearest earlier path they share. A path repeated on one side keeps its first
/// line there, so every path is one row.
#[must_use]
pub fn align(a: &[CompareLine], b: &[CompareLine]) -> Vec<AlignedRow> {
    let mut by_a: BTreeMap<&str, &CompareLine> = BTreeMap::new();
    let mut by_b: BTreeMap<&str, &CompareLine> = BTreeMap::new();
    let mut order: Vec<&str> = Vec::new();
    for l in a {
        if !by_a.contains_key(l.path.as_str()) {
            by_a.insert(l.path.as_str(), l);
            order.push(l.path.as_str());
        }
    }
    let mut cursor: Option<usize> = None;
    let mut seen_b: BTreeSet<&str> = BTreeSet::new();
    for l in b {
        let p = l.path.as_str();
        if !seen_b.insert(p) {
            continue;
        }
        by_b.insert(p, l);
        if by_a.contains_key(p) {
            cursor = order.iter().position(|x| *x == p);
        } else {
            let at = cursor.map_or(0, |c| c.saturating_add(1));
            order.insert(at.min(order.len()), p);
            cursor = Some(at);
        }
    }
    order
        .into_iter()
        .map(|p| {
            let (x, y) = (by_a.get(p).copied(), by_b.get(p).copied());
            let state = match (x, y) {
                (Some(x), Some(y)) if x.text == y.text => RowState::Same,
                (Some(_), Some(_)) => RowState::Changed,
                (Some(_), None) => RowState::Removed,
                (None, Some(_) | None) => RowState::Added,
            };
            AlignedRow {
                a: x.cloned(),
                b: y.cloned(),
                state,
                noisy: is_noisy(p),
            }
        })
        .collect()
}

/// Two objects lined up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectComparison {
    /// Every row, noisy ones included.
    pub rows: Vec<AlignedRow>,
}

impl ObjectComparison {
    /// The rows to draw: noisy ones only when `show_noisy`, unchanged ones only when not
    /// `differences_only`.
    #[must_use]
    pub fn visible(&self, show_noisy: bool, differences_only: bool) -> Vec<&AlignedRow> {
        self.rows
            .iter()
            .filter(|r| {
                (show_noisy || !r.noisy) && (!differences_only || r.state != RowState::Same)
            })
            .collect()
    }

    /// How many rows differ among the ones shown.
    #[must_use]
    pub fn differing(&self, show_noisy: bool) -> usize {
        self.visible(show_noisy, true).len()
    }

    /// How many rows are hidden as managed or noisy.
    #[must_use]
    pub fn hidden(&self) -> usize {
        self.rows.iter().filter(|r| r.noisy).count()
    }
}

/// What two Secrets say about one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyVerdict {
    /// Only B has the key.
    Added,
    /// Only A has the key.
    Removed,
    /// Both have it with different values (the sizes may be equal).
    Changed,
    /// Both have it with equal values.
    Same,
}

/// One key of two Secrets: its name, the value sizes in bytes and the verdict. No value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretKeyCompare {
    /// The key.
    pub name: String,
    /// Size of A's value in bytes, `None` when A has no such key.
    pub a_bytes: Option<u64>,
    /// Size of B's value in bytes, `None` when B has no such key.
    pub b_bytes: Option<u64>,
    /// The verdict.
    pub verdict: KeyVerdict,
}

/// Two Secrets compared by key name and size (rule D7): the values were compared where they were
/// read and are not part of this answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretComparison {
    /// Every key of either side, sorted by name (rule A7).
    pub keys: Vec<SecretKeyCompare>,
}

impl SecretComparison {
    /// How many keys have `verdict`.
    #[must_use]
    pub fn count(&self, verdict: KeyVerdict) -> usize {
        self.keys.iter().filter(|k| k.verdict == verdict).count()
    }
}

/// Builds the answer from each side's keys (name to size and an equality token). Two keys are
/// `Same` when their tokens are equal. The token is whatever the reader made of the value (a
/// digest); it is compared here and dropped.
#[must_use]
pub fn compare_secret_keys<T: PartialEq>(
    a: &BTreeMap<String, (u64, T)>,
    b: &BTreeMap<String, (u64, T)>,
) -> SecretComparison {
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    let keys = names
        .into_iter()
        .map(|name| {
            let (x, y) = (a.get(name), b.get(name));
            let verdict = match (x, y) {
                (Some(x), Some(y)) if x.1 == y.1 => KeyVerdict::Same,
                (Some(_), Some(_)) => KeyVerdict::Changed,
                (Some(_), None) => KeyVerdict::Removed,
                (None, Some(_) | None) => KeyVerdict::Added,
            };
            SecretKeyCompare {
                name: name.clone(),
                a_bytes: x.map(|v| v.0),
                b_bytes: y.map(|v| v.0),
                verdict,
            }
        })
        .collect();
    SecretComparison { keys }
}

#[cfg(test)]
mod tests;
