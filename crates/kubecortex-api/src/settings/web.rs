//! `[updates]` and `[git_hosts.github]` in `settings.toml` (Wave 36, rule F7):
//!
//! ```toml
//! [updates]
//! check = "weekly"          # "off" (the default) or "weekly"
//! last_checked = 1765284000 # seconds since 1970 (UTC), when the release feed was last asked
//!
//! [git_hosts.github]
//! login = "example-user"    # who GitHub said the token belongs to
//! connected_at = 1765284000 # when the token was checked and kept
//! ```
//!
//! The token is never here: it is in the OS keychain only (rule D7).

use kubecortex_core::{GitHostLink, SettingValue, SettingsIssue, UpdateCheck};
use toml_edit::{DocumentMut, Item, Table, value};

/// The `[updates]` table's name.
pub(super) const UPDATES: &str = "updates";
/// The `[git_hosts]` table's name.
pub(super) const GIT_HOSTS: &str = "git_hosts";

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

/// The connected GitHub login, when both its fields are readable.
pub(super) fn read_git_host(
    doc: &DocumentMut,
    issues: &mut Vec<SettingsIssue>,
) -> Option<GitHostLink> {
    let hosts = doc.get(GIT_HOSTS)?;
    let Some(github) = hosts.as_table_like().and_then(|t| t.get("github")) else {
        super::unknown(issues, GIT_HOSTS, "", hosts);
        return None;
    };
    let table = github.as_table_like();
    let login = table
        .and_then(|t| t.get("login"))
        .and_then(Item::as_str)
        .map(str::to_owned)
        .filter(|l| !l.is_empty());
    let at = table
        .and_then(|t| t.get("connected_at"))
        .and_then(Item::as_integer);
    if let (Some(login), Some(connected_at)) = (login, at) {
        Some(GitHostLink {
            login,
            connected_at,
        })
    } else {
        super::unknown(issues, GIT_HOSTS, "github", github);
        None
    }
}

fn table<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table, String> {
    if doc.get(name).is_none() {
        doc.insert(name, Item::Table(Table::new()));
    }
    doc.get_mut(name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| format!("{name} is not a table"))
}

/// Writes what changed: the choice, the last check, and the connected host (removed when `None`).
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
    if old.git_host != new.git_host {
        match &new.git_host {
            Some(link) => {
                let hosts = table(doc, GIT_HOSTS)?;
                let mut github = Table::new();
                github.insert("login", value(link.login.as_str()));
                github.insert("connected_at", value(link.connected_at));
                hosts.insert("github", Item::Table(github));
            }
            None => {
                doc.remove(GIT_HOSTS);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc and design/mock/NOTES.md F7
    //! (Updates: Off or Weekly; Git hosts: GitHub, token in the keychain only).
    use crate::SettingsStore;
    use kubecortex_core::{GitHostLink, SettingsIssue, UpdateCheck};

    #[test]
    fn the_choice_the_last_check_and_the_host_survive_a_restart_and_the_token_is_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        SettingsStore::open(&path)
            .update(|s| {
                s.update_check = UpdateCheck::Weekly;
                s.update_last_checked = Some(1_765_284_000);
                s.git_host = Some(GitHostLink {
                    login: "example-user".to_owned(),
                    connected_at: 1_765_284_100,
                });
            })
            .unwrap();
        let back = SettingsStore::open(&path).settings();
        assert_eq!(back.update_check, UpdateCheck::Weekly);
        assert_eq!(back.update_last_checked, Some(1_765_284_000));
        assert_eq!(back.git_host.unwrap().login, "example-user");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[updates]") && text.contains("check = \"weekly\""));
        assert!(text.contains("[git_hosts.github]"));
        assert!(!text.to_lowercase().contains("token"), "{text}");
        // Remove: the host and the check go back to the defaults and leave no key behind.
        SettingsStore::open(&path)
            .update(|s| {
                s.git_host = None;
                s.update_last_checked = None;
            })
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("git_hosts") && !text.contains("last_checked"),
            "{text}"
        );
    }

    #[test]
    fn nothing_is_checked_by_default() {
        // derived: rule D6 and the mock ("Only when you turn this on"): a missing file is Off.
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(&dir.path().join("settings.toml"));
        assert_eq!(store.settings().update_check, UpdateCheck::Off);
        assert_eq!(store.settings().update_last_checked, None);
        assert_eq!(store.settings().git_host, None);
    }

    #[test]
    fn an_unknown_choice_or_a_half_written_host_is_reported_and_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[updates]\ncheck = \"daily\"\n\n[git_hosts.github]\nlogin = \"example-user\"\n",
        )
        .unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.settings().update_check, UpdateCheck::Off);
        assert_eq!(store.settings().git_host, None);
        let keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|issue| match issue {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        assert_eq!(keys, ["updates.check", "git_hosts.github"]);
    }
}
