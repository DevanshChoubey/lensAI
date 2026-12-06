//! The line diff and the field-level changes between two documents (rule C5: one place for
//! every backend). Pure functions over text and parsed YAML.

use kubecortex_core::{DiffKind, DiffLine, FieldChange};
use serde_yaml::Value;
use similar::{ChangeTag, TextDiff};
use std::collections::BTreeMap;

/// Paths that change on every write or belong to the server, so they are never "your change".
const IGNORED_EXACT: &[&str] = &["metadata.resourceVersion", "metadata.generation"];
const IGNORED_PREFIX: &[&str] = &["metadata.managedFields", "status"];

/// The line diff of `before` against `after`, every line kept (the screen folds long runs of
/// unchanged lines itself). Line numbers are 1-based.
pub(crate) fn line_diff(before: &str, after: &str) -> Vec<DiffLine> {
    let diff = TextDiff::from_lines(before, after);
    diff.iter_all_changes()
        .map(|change| {
            let number = |index: Option<usize>| {
                index
                    .and_then(|i| i.checked_add(1))
                    .and_then(|n| u32::try_from(n).ok())
            };
            let kind = match change.tag() {
                ChangeTag::Equal => DiffKind::Same,
                ChangeTag::Insert => DiffKind::Added,
                ChangeTag::Delete => DiffKind::Removed,
            };
            DiffLine {
                kind,
                text: change.value().trim_end_matches(['\n', '\r']).to_owned(),
                old_line: number(change.old_index()),
                new_line: number(change.new_index()),
            }
        })
        .collect()
}

/// The fields whose value differs between two parsed documents, sorted by path. Server-owned
/// fields are left out. A field present on one side only has `None` on the other.
pub(crate) fn field_changes(before: &Value, after: &Value) -> Vec<FieldChange> {
    let mut old = BTreeMap::new();
    let mut new = BTreeMap::new();
    flatten(before, String::new(), &mut old);
    flatten(after, String::new(), &mut new);
    let mut paths: Vec<&String> = old.keys().chain(new.keys()).collect();
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| !ignored(path))
        .filter_map(|path| {
            let (b, a) = (old.get(path), new.get(path));
            (b != a).then(|| FieldChange {
                path: path.clone(),
                before: b.cloned(),
                after: a.cloned(),
            })
        })
        .collect()
}

fn ignored(path: &str) -> bool {
    IGNORED_EXACT.contains(&path)
        || IGNORED_PREFIX.iter().any(|p| {
            path == *p
                || path
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
        })
}

fn key_segment(key: &str) -> String {
    if key.is_empty() || key.contains(['.', '[', ']', '"']) || key.contains(char::is_whitespace) {
        format!("[{key:?}]")
    } else {
        key.to_owned()
    }
}

fn join(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else if segment.starts_with('[') {
        format!("{prefix}{segment}")
    } else {
        format!("{prefix}.{segment}")
    }
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("null".to_owned()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        Value::Tagged(tagged) => scalar(&tagged.value),
        Value::Sequence(_) | Value::Mapping(_) => None,
    }
}

/// Names of a list's items when every item has a unique string `name`, so a container is
/// addressed `containers[gateway]` and not by a position that moves.
fn item_names(items: &[Value]) -> Option<Vec<String>> {
    let names: Option<Vec<String>> = items
        .iter()
        .map(|item| item.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let names = names?;
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    (sorted.len() == names.len()).then_some(names)
}

fn flatten(value: &Value, path: String, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Mapping(map) => {
            if map.is_empty() && !path.is_empty() {
                out.insert(path.clone(), "{}".to_owned());
            }
            for (key, child) in map {
                let name = scalar(key).unwrap_or_else(|| "?".to_owned());
                flatten(child, join(&path, &key_segment(&name)), out);
            }
        }
        Value::Sequence(items) => {
            if items.is_empty() {
                out.insert(path, "[]".to_owned());
                return;
            }
            let names = item_names(items);
            for (index, item) in items.iter().enumerate() {
                let label = names
                    .as_ref()
                    .and_then(|n| n.get(index).cloned())
                    .unwrap_or_else(|| index.to_string());
                flatten(item, format!("{path}[{label}]"), out);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Tagged(_) => {
            if let Some(text) = scalar(value) {
                out.insert(path, text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Value {
        serde_yaml::from_str(text).unwrap()
    }

    #[test]
    fn the_diff_marks_added_and_removed_lines_with_one_based_numbers() {
        // provenance: derived by hand: replacing line 2 of a 3-line text removes old line 2 and
        // adds new line 2; the other lines are unchanged and keep their own numbers.
        let lines = line_diff("a\nb\nc\n", "a\nB\nc\n");
        let shown: Vec<(DiffKind, &str, Option<u32>, Option<u32>)> = lines
            .iter()
            .map(|l| (l.kind, l.text.as_str(), l.old_line, l.new_line))
            .collect();
        assert_eq!(
            shown,
            vec![
                (DiffKind::Same, "a", Some(1), Some(1)),
                (DiffKind::Removed, "b", Some(2), None),
                (DiffKind::Added, "B", None, Some(2)),
                (DiffKind::Same, "c", Some(3), Some(3)),
            ]
        );
    }

    #[test]
    fn changed_fields_are_named_by_path_with_containers_by_name() {
        // provenance: derived from design/mock/index.html SCREENS.yaml review state: the mock
        // lists `spec.replicas 3 to 4` and the container image change; containers are addressed
        // by their name so the path survives reordering.
        let before = doc(
            "spec:\n  replicas: 3\n  template:\n    spec:\n      containers:\n        - name: \
             gateway\n          image: a:1\n",
        );
        let after = doc(
            "spec:\n  replicas: 4\n  template:\n    spec:\n      containers:\n        - name: \
             gateway\n          image: a:2\n",
        );
        let changes = field_changes(&before, &after);
        let shown: Vec<(&str, Option<&str>, Option<&str>)> = changes
            .iter()
            .map(|c| (c.path.as_str(), c.before.as_deref(), c.after.as_deref()))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("spec.replicas", Some("3"), Some("4")),
                (
                    "spec.template.spec.containers[gateway].image",
                    Some("a:1"),
                    Some("a:2")
                ),
            ]
        );
    }

    #[test]
    fn server_owned_fields_never_count_as_a_change() {
        // provenance: derived from the Kubernetes API conventions: resourceVersion, generation,
        // managedFields and status are written by the server, not by the user's edit.
        let before =
            doc("metadata:\n  resourceVersion: '1'\n  generation: 2\nstatus:\n  ready: 1\n");
        let after =
            doc("metadata:\n  resourceVersion: '9'\n  generation: 3\nstatus:\n  ready: 2\n");
        assert_eq!(field_changes(&before, &after), vec![]);
    }

    #[test]
    fn added_and_removed_fields_have_one_side_empty_and_odd_keys_are_quoted() {
        // provenance: derived by hand from the path rules in docs/plans/wave-5.md step 0 as
        // built: a key with a dot or space is written ["key"]; a missing side is None.
        let before = doc("metadata:\n  annotations:\n    a.b/c: x\n");
        let after = doc("metadata:\n  annotations:\n    note here: y\n");
        let changes = field_changes(&before, &after);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].path, "metadata.annotations[\"a.b/c\"]");
        assert_eq!(
            (changes[0].before.as_deref(), changes[0].after.as_deref()),
            (Some("x"), None)
        );
        assert_eq!(changes[1].path, "metadata.annotations[\"note here\"]");
        assert_eq!(
            (changes[1].before.as_deref(), changes[1].after.as_deref()),
            (None, Some("y"))
        );
    }
}
