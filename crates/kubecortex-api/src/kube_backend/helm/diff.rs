//! The diff of two stored manifests and what a rollback or uninstall would change (rule D7).
//!
//! Secret objects show key names only. Every other object is screened by [`super::mask`] before
//! its text is rendered, then compared line by line.

use super::manifest::{ManifestError, Objects, is_kept, parse};
use super::mask::{NEW, OLD, SAME, Side, mask};
use kubecortex_core::{
    ChangeBody, ChangeKind, ManifestLine, ManifestLineKind, ObjectChange, ObjectKey, PlanChanges,
};
use serde_yaml::Value;
use similar::{ChangeTag, TextDiff};
use std::collections::BTreeMap;

const NOT_SHOWN: &str = "changed, value not shown";
const HIDDEN: &str = "(value not shown)";

/// The Secret's keys with where each value came from, and the value itself, for comparison in
/// memory. The map never leaves this module.
fn secret_values(object: &Value) -> BTreeMap<String, (bool, String)> {
    let mut out = BTreeMap::new();
    for (field, plain) in [("data", false), ("stringData", true)] {
        let Some(map) = object.get(field).and_then(Value::as_mapping) else {
            continue;
        };
        for (key, value) in map {
            let Some(key) = key.as_str() else { continue };
            let text = match value {
                Value::String(s) => s.clone(),
                other @ (Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::Sequence(_)
                | Value::Mapping(_)
                | Value::Tagged(_)) => serde_yaml::to_string(other).unwrap_or_default(),
            };
            out.insert(key.to_owned(), (plain, text));
        }
    }
    out
}

fn secret_body(old: Option<&Value>, new: Option<&Value>) -> ChangeBody {
    let before = old.map_or_default(secret_values);
    let after = new.map_or_default(secret_values);
    let added = after
        .keys()
        .filter(|k| !before.contains_key(*k))
        .cloned()
        .collect();
    let removed = before
        .keys()
        .filter(|k| !after.contains_key(*k))
        .cloned()
        .collect();
    let changed = after
        .iter()
        .filter(|(k, v)| before.get(*k).is_some_and(|b| b != *v))
        .map(|(k, _)| k.clone())
        .collect();
    ChangeBody::SecretKeys {
        added,
        removed,
        changed,
    }
}

fn render(value: Option<&Value>) -> String {
    value
        .and_then(|v| serde_yaml::to_string(v).ok())
        .unwrap_or_default()
}

fn replace_markers(text: &str) -> (String, bool) {
    let hidden = text.contains(OLD) || text.contains(NEW);
    let shown = text
        .replace(OLD, NOT_SHOWN)
        .replace(NEW, NOT_SHOWN)
        .replace(SAME, HIDDEN);
    (shown, hidden)
}

/// The screened lines of one object between two revisions. A line with a changed hidden value
/// is [`ManifestLineKind::Redacted`]; the removed and added halves of one such change collapse
/// into one line.
fn line_body(old: Option<&Value>, new: Option<&Value>) -> ChangeBody {
    let masked_old = old.map(|o| mask(o, new, Side::Old));
    let masked_new = new.map(|n| mask(n, old, Side::New));
    let (a, b) = (render(masked_old.as_ref()), render(masked_new.as_ref()));
    let diff = TextDiff::from_lines(&a, &b);
    let mut lines: Vec<ManifestLine> = Vec::new();
    for change in diff.iter_all_changes() {
        let tag = match change.tag() {
            ChangeTag::Equal => ManifestLineKind::Same,
            ChangeTag::Delete => ManifestLineKind::Removed,
            ChangeTag::Insert => ManifestLineKind::Added,
        };
        let (text, hidden) = replace_markers(change.value().trim_end_matches('\n'));
        let kind = if hidden {
            ManifestLineKind::Redacted
        } else {
            tag
        };
        let duplicate = kind == ManifestLineKind::Redacted
            && lines
                .last()
                .is_some_and(|l| l.kind == ManifestLineKind::Redacted && l.text == text);
        if !duplicate {
            lines.push(ManifestLine { kind, text });
        }
    }
    ChangeBody::Lines(lines)
}

fn body_of(key: &ObjectKey, old: Option<&Value>, new: Option<&Value>) -> ChangeBody {
    if key.kind == "Secret" {
        secret_body(old, new)
    } else {
        line_body(old, new)
    }
}

/// Compares two manifests, newest against the one before: every object of either, sorted by
/// kind, namespace and name.
pub(super) fn diff(from: &str, to: &str) -> Result<Vec<ObjectChange>, ManifestError> {
    let (old, new) = (parse(from)?, parse(to)?);
    let mut keys: Vec<&ObjectKey> = old.keys().chain(new.keys()).collect();
    keys.sort_by(|a, b| (&a.kind, &a.namespace, &a.name).cmp(&(&b.kind, &b.namespace, &b.name)));
    keys.dedup();
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        let (before, after) = (old.get(key), new.get(key));
        let change = match (before, after) {
            (None, Some(_)) => ChangeKind::Added,
            (Some(_), None) => ChangeKind::Removed,
            (Some(a), Some(b)) if a != b => ChangeKind::Changed,
            (Some(_), Some(_)) | (None, None) => ChangeKind::Unchanged,
        };
        let body = match change {
            ChangeKind::Unchanged => ChangeBody::None,
            ChangeKind::Added | ChangeKind::Removed | ChangeKind::Changed => {
                body_of(key, before, after)
            }
        };
        out.push(ObjectChange {
            kind: key.kind.clone(),
            namespace: key.namespace.clone(),
            name: key.name.clone(),
            change,
            body,
        });
    }
    Ok(out)
}

/// What a rollback from `current` to `to` would change: the objects that differ, and how many do
/// not.
pub(super) fn rollback_changes(current: &str, to: &str) -> Result<PlanChanges, ManifestError> {
    let (old, new): (Objects, Objects) = (parse(current)?, parse(to)?);
    let mut changed = Vec::new();
    let mut unchanged = 0_u32;
    for key in old
        .keys()
        .chain(new.keys().filter(|k| !old.contains_key(*k)))
    {
        if old.get(key) == new.get(key) {
            unchanged = unchanged.saturating_add(1);
        } else {
            changed.push(key.clone());
        }
    }
    changed.sort();
    Ok(PlanChanges::Rollback { changed, unchanged })
}

/// What an uninstall of the revision whose manifest is `current` deletes and what stays.
pub(super) fn uninstall_changes(
    current: &str,
    revisions: u32,
) -> Result<PlanChanges, ManifestError> {
    let (mut objects, mut kept) = (Vec::new(), Vec::new());
    for (key, value) in parse(current)? {
        if is_kept(&value) {
            kept.push(key);
        } else {
            objects.push(key);
        }
    }
    Ok(PlanChanges::Uninstall {
        objects,
        kept,
        revisions,
    })
}
