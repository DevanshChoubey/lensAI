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
/// The pre-rename tools folder under the home directory (the toolbox's `~/.kubecortex/bin`).
const HOME_PAIR: (&str, &str) = (".lensai", ".kubecortex");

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

/// Copies each pre-rename directory under `config_dir`, `cache_dir` and `home_dir` to its new name
/// when only the old one exists. Never removes anything and never fails; each outcome says what happened.
pub fn migrate_renamed_dirs(
    config_dir: Option<&Path>,
    cache_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Vec<DirOutcome> {
    let _span = tracing::info_span!("migrate_renamed_dirs").entered();
    let config = config_dir.into_iter().flat_map(|dir| {
        CONFIG_PAIRS
            .iter()
            .map(move |(old, new)| (dir.join(old), dir.join(new)))
    });
    let cache = cache_dir
        .into_iter()
        .map(|dir| (dir.join(CACHE_PAIR.0), dir.join(CACHE_PAIR.1)));
    let home = home_dir
        .into_iter()
        .map(|dir| (dir.join(HOME_PAIR.0), dir.join(HOME_PAIR.1)));
    config
        .chain(cache)
        .chain(home)
        .map(|(from, to)| {
            let result = migrate_dir(&from, &to);
            DirOutcome { from, to, result }
        })
        .collect()
}

/// Copies `from` to `to` when nothing is at `to` and `from` is a directory.
pub fn migrate_dir(from: &Path, to: &Path) -> DirMigration {
    // Anything at the new path, even a dangling link or a plain file, counts as there: it is the
    // user's and is never replaced.
    if to.symlink_metadata().is_ok() {
        return DirMigration::AlreadyThere;
    }
    if !from.is_dir() {
        return DirMigration::NothingToCopy;
    }
    let staging = staging_path(to);
    match copy_then_rename(from, &staging, to) {
        Ok(()) => DirMigration::Copied,
        Err(error) => {
            // Best effort: a staging directory left behind is replaced by the next attempt.
            if let Err(cleanup) = std::fs::remove_dir_all(&staging) {
                tracing::debug!(%cleanup, "the staging directory was not removed");
            }
            DirMigration::Failed {
                reason: error.to_string(),
            }
        }
    }
}

/// The hidden sibling the copy is built in: `.<name>.migrating` beside `to`.
fn staging_path(to: &Path) -> PathBuf {
    let name = to
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    to.with_file_name(format!(".{name}.migrating"))
}

fn copy_then_rename(from: &Path, staging: &Path, to: &Path) -> std::io::Result<()> {
    if staging.symlink_metadata().is_ok() {
        // Left by a run that stopped half way: it is ours and incomplete.
        std::fs::remove_dir_all(staging)?;
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    copy_tree(from, staging)?;
    std::fs::rename(staging, to)
}

/// Copies the directory `from` to `to`, which must not exist, keeping modes and never following a
/// link inside it.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            copy_link(&source, &target)?;
        } else if kind.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            // `fs::copy` keeps the file's permission bits (0600 stays 0600).
            std::fs::copy(&source, &target)?;
        }
    }
    // Last, so a read-only source directory does not stop its own copy being filled.
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())
}

#[cfg(unix)]
fn copy_link(source: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, target)
}

#[cfg(not(unix))]
fn copy_link(source: &Path, _target: &Path) -> std::io::Result<()> {
    // A Windows link needs to know whether it points at a file or a directory, and following it
    // to find out is what this copy never does; the link is left out and said so.
    tracing::warn!(link = %source.display(), "a link in a pre-rename directory was not copied");
    Ok(())
}

#[cfg(test)]
#[path = "rename_dirs_tests.rs"]
mod tests;
