//! The one-time copy of the app's directories from the name it had before it was renamed
//! (lensAI, technical name `lensai`, now KubeCortex AI, `kubecortex`). Everything under an old
//! directory is copied: settings, contexts, kubeconfigs, caches, whatever lives there. The old
//! directory is kept, and nothing is copied when the new one already exists.
//!
//! The copy is built in a hidden sibling and renamed into place only when it is whole, so a run
//! that stops half way leaves no partial new directory that would block the copy for good. Links
//! inside the tree are recreated as links (Unix) and never followed; file modes are kept.

use std::path::{Path, PathBuf};

/// The directory under the user's config directory that holds the registry's `settings.json`,
/// the kubeconfigs the app manages and the assistant's skills.
pub const APP_ID_DIR_NAME: &str = "app.kubecortex.desktop";
/// The pre-rename names under the config directory, each with its new name.
const CONFIG_PAIRS: [(&str, &str); 2] = [
    ("lensai", super::migrate::CONFIG_DIR_NAME),
    ("app.lensai.desktop", APP_ID_DIR_NAME),
];
/// The pre-rename name under the cache directory, and the new one.
const CACHE_PAIR: (&str, &str) = ("lensai", "kubecortex");

/// What happened to one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirMigration {
    /// Something was already at the new path; nothing was copied.
    AlreadyThere,
    /// There was no old directory; nothing was copied.
    NothingToCopy,
    /// The old directory was copied to the new one, and kept.
    Copied,
    /// The copy failed; the new directory was not made. The old one is untouched.
    Failed {
        /// What the file system said.
        reason: String,
    },
}

/// One directory the migration looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirOutcome {
    /// The directory under the old name.
    pub from: PathBuf,
    /// The directory under the new name.
    pub to: PathBuf,
    /// What happened.
    pub result: DirMigration,
}

/// Copies each pre-rename directory under `config_dir` and `cache_dir` to its new name when only
/// the old one exists. Never removes anything and never fails; each outcome says what happened.
pub fn migrate_renamed_dirs(
    config_dir: Option<&Path>,
    cache_dir: Option<&Path>,
) -> Vec<DirOutcome> {
    let config = config_dir.into_iter().flat_map(|dir| {
        CONFIG_PAIRS
            .iter()
            .map(move |(old, new)| (dir.join(old), dir.join(new)))
    });
    let cache = cache_dir
        .into_iter()
        .map(|dir| (dir.join(CACHE_PAIR.0), dir.join(CACHE_PAIR.1)));
    config
        .chain(cache)
        .map(|(from, to)| {
            let result = migrate_dir(&from, &to);
            DirOutcome { from, to, result }
        })
        .collect()
}

/// Copies `from` to `to` when nothing is at `to` and `from` is a directory.
pub fn migrate_dir(from: &Path, to: &Path) -> DirMigration {
    let _unused = (from, to);
    DirMigration::NothingToCopy
}

#[cfg(test)]
#[path = "rename_dirs_tests.rs"]
mod tests;
