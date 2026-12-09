//! `[problems_seen]` in `settings.toml` (Wave 37): when the user last looked at a context's
//! Problems list, in seconds since 1970 (UTC), by context name. A problem first seen after that
//! time is New. A context not in the table has not been looked at.
//!
//! ```toml
//! [problems_seen]
//! "staging-eu" = 1796824500
//! ```

use kubecortex_core::SettingsIssue;
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, value};

/// The table's name.
pub(super) const TABLE: &str = "problems_seen";

/// Every whole, non-negative time; anything else is an issue and the context counts as not seen.
pub(super) fn read(doc: &DocumentMut, issues: &mut Vec<SettingsIssue>) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    let Some(table) = doc.get(TABLE).and_then(Item::as_table_like) else {
        return out;
    };
    for (context, item) in table.iter() {
        match item.as_integer().filter(|t| *t >= 0) {
            Some(t) => {
                out.insert(context.to_owned(), t);
            }
            None => super::unknown(issues, TABLE, context, item),
        }
    }
    out
}

/// Writes the times that changed.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &BTreeMap<String, i64>,
    new: &BTreeMap<String, i64>,
) -> Result<(), String> {
    let contexts: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for context in contexts {
        super::set_opt(
            doc,
            (TABLE, context),
            (&old.get(context), &new.get(context)),
            |t| t.map(|t| value(*t)),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and the mock's "You last looked
    //! at 13:55" (`design/mock/index.html`, Problems grouped by cause).
    use crate::SettingsStore;
    use kubecortex_core::SettingsIssue;

    #[test]
    fn the_time_last_looked_is_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        SettingsStore::open(&path)
            .update(|s| {
                s.problems_seen.insert("staging-eu".into(), 1_796_824_500);
            })
            .unwrap();
        assert_eq!(
            SettingsStore::open(&path).settings().problems_seen,
            [("staging-eu".to_owned(), 1_796_824_500)].into()
        );
    }

    #[test]
    fn a_time_that_cannot_be_right_is_reported_and_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[problems_seen]\na = 100\nb = -3\nc = \"yesterday\"\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(
            store.settings().problems_seen,
            [("a".to_owned(), 100)].into()
        );
        let keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|i| match i {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        assert_eq!(keys, ["problems_seen.b", "problems_seen.c"]);
    }
}
