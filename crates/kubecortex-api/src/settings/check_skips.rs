//! `[check_skips]` in `settings.toml` (Wave 39): the Best practice checks the user skipped, by
//! context. Each entry is `check:Kind:namespace/name` (see `CheckSkips::key_of`). Nothing is
//! written to the cluster.
//!
//! ```toml
//! [check_skips]
//! "staging-eu" = ["replica:Deployment:monitoring/metrics-relay"]
//! ```
//!
//! An entry that is not that shape, or names a check or kind this version does not know, is a
//! settings issue and is dropped from the list (never silently kept as a skip of something else).

use kubecortex_core::{CheckSkips, SettingsIssue};
use std::collections::BTreeMap;
use toml_edit::{Array, DocumentMut, Item, Value, value};

/// The table's name.
pub(super) const TABLE: &str = "check_skips";

/// Every valid entry, sorted and without repeats; anything else is an issue.
pub(super) fn read(
    doc: &DocumentMut,
    issues: &mut Vec<SettingsIssue>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Some(table) = doc.get(TABLE).and_then(Item::as_table_like) else {
        return out;
    };
    for (context, item) in table.iter() {
        let Some(list) = item.as_array() else {
            super::unknown(issues, TABLE, context, item);
            continue;
        };
        let mut keys = Vec::new();
        for (i, entry) in list.iter().enumerate() {
            let ok = entry
                .as_str()
                .filter(|text| CheckSkips::parse_key(text).is_some());
            match ok {
                Some(text) => keys.push(text.to_owned()),
                None => issues.push(SettingsIssue::UnknownValue {
                    key: format!("{TABLE}.{context}[{i}]"),
                    value: entry.to_string().trim().to_owned(),
                }),
            }
        }
        keys.sort();
        keys.dedup();
        if !keys.is_empty() {
            out.insert(context.to_owned(), keys);
        }
    }
    out
}

/// Writes the lists that changed. An empty list removes the context's entry.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &BTreeMap<String, Vec<String>>,
    new: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let contexts: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for context in contexts {
        super::set_opt(
            doc,
            (TABLE, context),
            (&old.get(context), &new.get(context)),
            |keys| {
                keys.map(|keys| {
                    let array: Array = keys.iter().map(|k| Value::from(k.as_str())).collect();
                    value(array)
                })
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and the mock's skip keys
    //! (`design/mock/index.html`, "Best practice"), which this wave extends with the kind and
    //! namespace because a name alone repeats across namespaces.
    use crate::SettingsStore;
    use kubecortex_core::SettingsIssue;

    #[test]
    fn skips_are_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        SettingsStore::open(&path)
            .update(|s| {
                s.check_skips.insert(
                    "staging-eu".into(),
                    vec!["replica:Deployment:monitoring/metrics-relay".into()],
                );
            })
            .unwrap();
        assert_eq!(
            SettingsStore::open(&path).settings().check_skips,
            [(
                "staging-eu".to_owned(),
                vec!["replica:Deployment:monitoring/metrics-relay".to_owned()]
            )]
            .into()
        );
    }

    #[test]
    fn removing_the_last_skip_removes_the_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let store = SettingsStore::open(&path);
        store
            .update(|s| {
                s.check_skips
                    .insert("c".into(), vec!["pdb:Deployment:a/b".into()]);
            })
            .unwrap();
        store.update(|s| s.check_skips.clear()).unwrap();
        assert!(SettingsStore::open(&path).settings().check_skips.is_empty());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("pdb:"));
    }

    #[test]
    fn an_unknown_check_or_a_bad_shape_is_reported_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[check_skips]\nc = [\"replica:Deployment:a/b\", \"nope:Deployment:a/b\", \"pdb:Deployment:x\", 5, \"replica:Deployment:a/b\"]\nd = \"text\"\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(
            store.settings().check_skips,
            [("c".to_owned(), vec!["replica:Deployment:a/b".to_owned()])].into()
        );
        let keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|i| match i {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        assert_eq!(
            keys,
            [
                "check_skips.c[1]",
                "check_skips.c[2]",
                "check_skips.c[3]",
                "check_skips.d"
            ]
        );
    }
}
