//! Where `settings.toml` lives, and the one-time move from the names the app had before it was
//! renamed (`lensai`, and `lens-oss` before that; now KubeCortex AI). The old file holds the user's protected (production) flags
//! (rule A11), so losing it would silently drop them: the old file is copied, never moved, and a
//! failed copy reads the old file in place rather than starting from the defaults.

use std::path::{Path, PathBuf};

/// The directory under the user's config directory that holds `settings.toml`.
pub const CONFIG_DIR_NAME: &str = "kubecortex";
/// The directory the app used before its first rename (lens-oss). Read only to migrate it.
pub const LEGACY_CONFIG_DIR_NAME: &str = "lens-oss";
/// The directory lensAI used, before the rename to KubeCortex AI. Read only to migrate it.
const LENSAI_CONFIG_DIR_NAME: &str = "lensai";
/// The old directories, newest first. The first that holds a `settings.toml` is the one used.
const LEGACY_DIR_NAMES: [&str; 2] = [LENSAI_CONFIG_DIR_NAME, LEGACY_CONFIG_DIR_NAME];
const FILE_NAME: &str = "settings.toml";

/// The audit log (`audit.jsonl`, append-only, 0600, capped at 5 MB with one rotation) beside the
/// settings file at `settings_file`, so the record of turning production off (rule A11) stays on
/// the machine with the setting it records. The directory is created if it is missing; the log
/// itself fails open (a lost line is logged and never blocks a change).
pub fn open_audit_log(
    settings_file: &Path,
) -> std::sync::Arc<dyn kubecortex_capability::audit::AuditSink> {
    let path = settings_file.with_file_name("audit.jsonl");
    if let Some(dir) = path.parent() {
        // A directory that cannot be made shows up as the log's own "could not write" message.
        let _ = std::fs::create_dir_all(dir);
    }
    std::sync::Arc::new(kubecortex_capability::audit::JsonlAuditLog::new(
        path,
        5 * 1024 * 1024,
    ))
}

/// The `settings.toml` to open under `config_dir`. When `<config_dir>/kubecortex/settings.toml`
/// does not exist and `<config_dir>/lensai/settings.toml` (else `<config_dir>/lens-oss/settings.toml`)
/// does, the old file is copied to the new place first (with mode 0600, atomically) and kept. If
/// that copy fails, the old file's path is returned, so its protected flags still apply; the store
/// then reads and writes it there. Never fails and never removes a file.
pub fn settings_path(config_dir: &Path) -> PathBuf {
    let current = config_dir.join(CONFIG_DIR_NAME).join(FILE_NAME);
    // An error here (the new directory is a plain file, say) means the file cannot be read
    // either, so it counts as missing; the copy below then fails and the old file is used.
    if current.try_exists().unwrap_or(false) {
        return current;
    }
    for name in LEGACY_DIR_NAMES {
        let legacy = config_dir.join(name).join(FILE_NAME);
        let text = match std::fs::read_to_string(&legacy) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            // The old file is there but unreadable: open it in place, so the store reports it
            // and refuses to write, rather than starting from the defaults with its flags gone.
            Err(error) => {
                tracing::warn!(%error, "the pre-rename settings.toml could not be read");
                return legacy;
            }
        };
        return copied(current, legacy, &text);
    }
    current
}

/// Writes `text` (the old file) to `current`; on failure the old file is used in place.
fn copied(current: PathBuf, legacy: PathBuf, text: &str) -> PathBuf {
    match super::write_atomic(&current, text) {
        Ok(()) => {
            tracing::info!(from = %legacy.display(), "copied settings.toml from a pre-rename directory");
            current
        }
        Err(error) => {
            tracing::warn!(%error, "could not copy the pre-rename settings.toml; using it in place");
            legacy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsStore;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn config_dir(name: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kubecortex-migrate-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const OLD: &str = "# kept comment\n[clusters]\nprotected = [\"prod-payments\"]\n";

    fn write_old(dir: &Path) -> PathBuf {
        let old = dir.join(LEGACY_CONFIG_DIR_NAME).join(FILE_NAME);
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, OLD).unwrap();
        old
    }

    #[test]
    fn the_old_file_is_copied_once_and_kept_so_no_production_flag_is_lost() {
        // provenance: derived from the rename task: `<config>/lens-oss/settings.toml` is copied
        // to `<config>/kubecortex/settings.toml` when only the old one exists, the old file kept, and
        // its `clusters.protected` names still apply (rule A11).
        let dir = config_dir("old-only");
        let old = write_old(&dir);
        let path = settings_path(&dir);
        assert_eq!(path, dir.join("kubecortex").join("settings.toml"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), OLD);
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            OLD,
            "the old file is kept"
        );
        assert!(SettingsStore::open(&path).is_protected("prod-payments"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Once copied, a later change to the old file is not copied again.
        std::fs::write(&old, "[clusters]\nprotected = []\n").unwrap();
        assert_eq!(settings_path(&dir), path);
        assert!(SettingsStore::open(&path).is_protected("prod-payments"));
    }

    #[test]
    fn an_existing_new_file_is_left_alone() {
        // provenance: derived from the rename task: the copy happens only when the new file does
        // not exist.
        let dir = config_dir("both");
        write_old(&dir);
        let new = dir.join("kubecortex").join("settings.toml");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::write(&new, "[appearance]\ntheme = \"dark\"\n").unwrap();
        assert_eq!(settings_path(&dir), new);
        assert_eq!(
            std::fs::read_to_string(&new).unwrap(),
            "[appearance]\ntheme = \"dark\"\n"
        );
    }

    #[test]
    fn with_neither_file_nothing_is_created() {
        // provenance: derived from the store's module doc: a missing file is the defaults.
        let dir = config_dir("neither");
        let path = settings_path(&dir);
        assert_eq!(path, dir.join("kubecortex").join("settings.toml"));
        assert!(!path.exists());
        assert!(!dir.join("kubecortex").exists());
    }

    #[test]
    fn a_failed_copy_reads_the_old_file_in_place() {
        // provenance: derived from rule A11 (fail closed): when the new directory cannot be made
        // (a plain file stands where it should be), the old file is used so its protected flags
        // still apply, rather than the defaults.
        let dir = config_dir("blocked");
        let old = write_old(&dir);
        std::fs::write(dir.join("kubecortex"), "not a directory").unwrap();
        let path = settings_path(&dir);
        assert_eq!(path, old);
        assert!(SettingsStore::open(&path).is_protected("prod-payments"));
    }
}
