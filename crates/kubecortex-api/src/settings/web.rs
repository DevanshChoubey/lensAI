//! `[updates]` in `settings.toml` (Wave 36, rule F7):
//!
//! ```toml
//! [updates]
//! check = "weekly"          # "off" (the default) or "weekly"
//! last_checked = 1765284000 # seconds since 1970 (UTC), when the release feed was last asked
//! ```
//!
//! Builds before 2026-12-12 also wrote `[git_hosts.github]` (the login and time of a GitHub token
//! kept in the keychain, for a pull-request flow that was dropped). It is read as nothing and
//! removed at the next write; the keychain item is removed at start (`forget_git_host_token`).

use kubecortex_core::{SettingValue, SettingsIssue, UpdateCheck};
use toml_edit::{DocumentMut, Item, Table, value};

/// The `[updates]` table's name.
pub(super) const UPDATES: &str = "updates";
/// The table builds before 2026-12-12 wrote for the dropped Settings > Git hosts pane.
const OLD_GIT_HOSTS: &str = "git_hosts";

fn integer(
    doc: &DocumentMut,
    table: &str,
    key: &str,
    issues: &mut Vec<SettingsIssue>,
) -> Option<i64> {
    let found = super::item(doc, table, key)?;
    let n = found.as_integer();
    if n.is_none() {
        super::unknown(issues, table, key, found);
    }
    n
}

/// The update check choice and when it last ran.
pub(super) fn read_updates(
    doc: &DocumentMut,
    issues: &mut Vec<SettingsIssue>,
) -> (UpdateCheck, Option<i64>) {
    let check = super::read_enum(doc, UPDATES, "check", UpdateCheck::Off, issues);
    (check, integer(doc, UPDATES, "last_checked", issues))
}

fn table<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table, String> {
    if doc.get(name).is_none() {
        doc.insert(name, Item::Table(Table::new()));
    }
    doc.get_mut(name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| format!("{name} is not a table"))
}

/// Writes what changed: the choice and the last check. Any write drops the old `[git_hosts]`.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &kubecortex_core::Settings,
    new: &kubecortex_core::Settings,
) -> Result<(), String> {
    if old.update_check != new.update_check {
        table(doc, UPDATES)?.insert("check", value(new.update_check.key()));
    }
    if old.update_last_checked != new.update_last_checked {
        let t = table(doc, UPDATES)?;
        match new.update_last_checked {
            Some(at) => {
                t.insert("last_checked", value(at));
            }
            None => {
                t.remove("last_checked");
            }
        }
    }
    doc.remove(OLD_GIT_HOSTS);
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and design/mock/NOTES.md F7
    //! (Updates: Off or Weekly).
    use crate::SettingsStore;
    use kubecortex_core::{SettingsIssue, UpdateCheck};

    #[test]
    fn the_choice_and_the_last_check_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        SettingsStore::open(&path)
            .update(|s| {
                s.update_check = UpdateCheck::Weekly;
                s.update_last_checked = Some(1_765_284_000);
            })
            .unwrap();
        let back = SettingsStore::open(&path).settings();
        assert_eq!(back.update_check, UpdateCheck::Weekly);
        assert_eq!(back.update_last_checked, Some(1_765_284_000));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[updates]") && text.contains("check = \"weekly\""));
        assert!(!text.to_lowercase().contains("token"), "{text}");
        // The check goes back to the default and leaves no key behind.
        SettingsStore::open(&path)
            .update(|s| {
                s.update_last_checked = None;
            })
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("last_checked"), "{text}");
    }

    #[test]
    fn nothing_is_checked_by_default() {
        // derived: rule D6 and the mock ("Only when you turn this on"): a missing file is Off.
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(&dir.path().join("settings.toml"));
        assert_eq!(store.settings().update_check, UpdateCheck::Off);
        assert_eq!(store.settings().update_last_checked, None);
    }

    #[test]
    fn an_unknown_choice_is_reported_and_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[updates]\ncheck = \"daily\"\n\n[git_hosts.github]\nlogin = \"example-user\"\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.settings().update_check, UpdateCheck::Off);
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
            ["updates.check"],
            "a half-written old [git_hosts] table is not reported: nothing reads it"
        );
    }
    #[test]
    fn an_old_git_host_table_still_loads_and_the_next_save_drops_it() {
        // derived: the Git hosts pane is gone (owner decision 2026-12-12), so a file written by
        // an earlier build must still load with nothing reported, and its `[git_hosts]` table
        // must not outlive the next write.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[updates]\ncheck = \"weekly\"\n\n[git_hosts.github]\nlogin = \"example-user\"\nconnected_at = 1765284100\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert!(store.issues().is_empty(), "{:?}", store.issues());
        assert_eq!(store.settings().update_check, UpdateCheck::Weekly);
        store
            .update(|s| s.update_last_checked = Some(1_765_284_000))
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("git_hosts"), "{text}");
        assert!(!text.contains("example-user"), "{text}");
        assert!(text.contains("check = \"weekly\""), "{text}");
        assert_eq!(
            SettingsStore::open(&path).settings().update_last_checked,
            Some(1_765_284_000)
        );
    }
}
