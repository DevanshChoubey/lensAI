//! `[pods_columns]` in `settings.toml` (Wave 24): the widths the user dragged the columns of the
//! Pods list to, in whole points. A column missing from the table has its own width.
//!
//! ```toml
//! [pods_columns]
//! name = 420
//! ```

use kubecortex_core::{PODS_COLUMN_WIDTHS, SettingsIssue};
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, value};

/// The table's name.
pub(super) const TABLE: &str = "pods_columns";

/// Every width in range; anything else is an issue and the column keeps its own width.
pub(super) fn read(doc: &DocumentMut, issues: &mut Vec<SettingsIssue>) -> BTreeMap<String, u16> {
    let mut out = BTreeMap::new();
    let Some(table) = doc.get(TABLE).and_then(Item::as_table_like) else {
        return out;
    };
    for (column, item) in table.iter() {
        let width = item
            .as_integer()
            .and_then(|w| u16::try_from(w).ok())
            .filter(|w| PODS_COLUMN_WIDTHS.contains(w));
        match width {
            Some(width) => {
                out.insert(column.to_owned(), width);
            }
            None => super::unknown(issues, TABLE, column, item),
        }
    }
    out
}

/// Writes the widths that changed; a column back at its own width is removed.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &BTreeMap<String, u16>,
    new: &BTreeMap<String, u16>,
) -> Result<(), String> {
    let columns: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for column in columns {
        super::set_opt(
            doc,
            (TABLE, column),
            (&old.get(column), &new.get(column)),
            |width| width.map(|w| value(i64::from(*w))),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and the owner's decision of
    //! 2026-12-05 ("column widths are remembered after the app closes").
    use crate::SettingsStore;
    use kubecortex_core::SettingsIssue;

    #[test]
    fn a_width_is_there_again_after_a_restart_and_gone_once_it_is_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let set = |width: Option<u16>| {
            SettingsStore::open(&path)
                .update(|s| match width {
                    Some(width) => drop(s.pods_columns.insert("name".into(), width)),
                    None => drop(s.pods_columns.remove("name")),
                })
                .unwrap();
            SettingsStore::open(&path).settings().pods_columns
        };
        assert_eq!(set(Some(420)), [("name".to_owned(), 420)].into());
        assert_eq!(set(None), [].into());
    }

    #[test]
    fn a_width_that_cannot_be_right_is_reported_and_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[pods_columns]\nname = 420\ncpu = -3\nmemory = 99999\nnode = \"wide\"\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(
            store.settings().pods_columns,
            [("name".to_owned(), 420)].into()
        );
        let keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|issue| match issue {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        assert_eq!(
            keys,
            [
                "pods_columns.cpu",
                "pods_columns.memory",
                "pods_columns.node"
            ]
        );
    }
}
