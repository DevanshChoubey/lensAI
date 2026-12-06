//! Tests for the copy of the lensAI directories on the first launch after the rename. Each test
//! carries its provenance.

use super::*;
use crate::settings::{SettingsStore, settings_path};
use std::sync::atomic::{AtomicU32, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "kubecortex-rename-dirs-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The fictional state an older build left: settings with a protected context, a pasted
/// kubeconfig, the registry settings, and the Argo CD cache.
fn old_state(config: &Path, cache: &Path) {
    write(
        &config.join("lensai/settings.toml"),
        "[clusters]\nprotected = [\"prod-payments\"]\n",
    );
    write(&config.join("lensai/history/conversations.json"), "[]\n");
    write(
        &config.join("app.lensai.desktop/kubeconfigs/staging-eu.yaml"),
        "apiVersion: v1\nkind: Config\n",
    );
    write(
        &config.join("app.lensai.desktop/settings.json"),
        "{\"lensai.assistant\":{\"enabled\":false}}\n",
    );
    write(&cache.join("lensai/argo/staging-eu.json"), "{}\n");
}

#[test]
fn only_the_old_directories_are_copied_whole_and_kept() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Old directories only: everything is copied, the old ones are left in place.
    let root = scratch("old-only");
    let (config, cache) = (root.join("config"), root.join("cache"));
    old_state(&config, &cache);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let private = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(config.join("lensai/settings.toml"), private).unwrap();
        let dir = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(config.join("lensai"), dir).unwrap();
    }

    let outcomes = migrate_renamed_dirs(Some(&config), Some(&cache), None);

    assert_eq!(outcomes.len(), 3);
    assert!(
        outcomes.iter().all(|o| o.result == DirMigration::Copied),
        "{outcomes:?}"
    );
    for (old, new) in [
        (
            "config/lensai/settings.toml",
            "config/kubecortex/settings.toml",
        ),
        (
            "config/lensai/history/conversations.json",
            "config/kubecortex/history/conversations.json",
        ),
        (
            "config/app.lensai.desktop/kubeconfigs/staging-eu.yaml",
            "config/app.kubecortex.desktop/kubeconfigs/staging-eu.yaml",
        ),
        (
            "config/app.lensai.desktop/settings.json",
            "config/app.kubecortex.desktop/settings.json",
        ),
        (
            "cache/lensai/argo/staging-eu.json",
            "cache/kubecortex/argo/staging-eu.json",
        ),
    ] {
        assert_eq!(read(&root.join(new)), read(&root.join(old)), "{new}");
    }
    // The old directories are left in place, and no staging directory is left behind.
    assert!(config.join("lensai/settings.toml").is_file());
    assert!(config.join("app.lensai.desktop/settings.json").is_file());
    assert!(cache.join("lensai/argo/staging-eu.json").is_file());
    assert!(!config.join(".kubecortex.migrating").exists());
    // Settings opened from the copy keep their protected contexts (rule A11).
    let path = settings_path(&config);
    assert_eq!(path, config.join("kubecortex/settings.toml"));
    assert!(SettingsStore::open(&path).is_protected("prod-payments"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&config.join("kubecortex/settings.toml")), 0o600);
        assert_eq!(mode(&config.join("kubecortex")), 0o700);
    }
}

#[test]
fn with_both_directories_the_new_one_is_left_alone() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Both directories: the new one is kept as it is.
    let root = scratch("both");
    let (config, cache) = (root.join("config"), root.join("cache"));
    old_state(&config, &cache);
    write(
        &config.join("kubecortex/settings.toml"),
        "[appearance]\ntheme = \"dark\"\n",
    );
    write(&config.join("app.kubecortex.desktop/settings.json"), "{}\n");
    write(&cache.join("kubecortex/argo/other.json"), "{}\n");

    let outcomes = migrate_renamed_dirs(Some(&config), Some(&cache), None);

    assert!(
        outcomes
            .iter()
            .all(|o| o.result == DirMigration::AlreadyThere),
        "{outcomes:?}"
    );
    assert_eq!(
        read(&config.join("kubecortex/settings.toml")),
        "[appearance]\ntheme = \"dark\"\n"
    );
    assert!(!config.join("kubecortex/history").exists());
    assert!(!config.join("app.kubecortex.desktop/kubeconfigs").exists());
    assert!(!cache.join("kubecortex/argo/staging-eu.json").exists());
    assert!(config.join("lensai/settings.toml").is_file());
}

#[test]
fn with_neither_directory_nothing_is_made() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Neither directory: nothing is made.
    let root = scratch("neither");
    let (config, cache) = (root.join("config"), root.join("cache"));

    let outcomes = migrate_renamed_dirs(Some(&config), Some(&cache), None);

    assert!(
        outcomes
            .iter()
            .all(|o| o.result == DirMigration::NothingToCopy),
        "{outcomes:?}"
    );
    assert!(!config.exists());
    assert!(!cache.exists());
}

#[test]
fn a_copy_left_half_done_is_replaced_by_a_whole_one() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Nothing is lost when a copy stopped half way.
    let root = scratch("half");
    let (config, cache) = (root.join("config"), root.join("cache"));
    old_state(&config, &cache);
    // A run that stopped half way left its staging directory with one file of two.
    write(
        &config.join(".kubecortex.migrating/history/conversations.json"),
        "[]\n",
    );

    migrate_renamed_dirs(Some(&config), Some(&cache), None);

    assert!(config.join("kubecortex/settings.toml").is_file());
    assert!(!config.join(".kubecortex.migrating").exists());
}

#[cfg(unix)]
#[test]
fn a_link_inside_is_copied_as_a_link_and_not_followed() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Everything is copied, links as links.
    let root = scratch("link");
    let config = root.join("config");
    write(&root.join("elsewhere/notes.txt"), "not ours\n");
    write(&config.join("lensai/settings.toml"), "");
    std::os::unix::fs::symlink(root.join("elsewhere"), config.join("lensai/linked")).unwrap();

    migrate_renamed_dirs(Some(&config), None, None);

    let link = config.join("kubecortex/linked");
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_link(&link).unwrap(), root.join("elsewhere"));
}

#[test]
fn a_plain_file_at_the_new_name_blocks_the_copy_and_the_old_settings_are_read_in_place() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // Fail closed (rule A11): the protected flags in the old settings still apply.
    let root = scratch("blocked");
    let config = root.join("config");
    old_state(&config, &root.join("cache"));
    std::fs::write(config.join("kubecortex"), "not a directory").unwrap();

    let outcomes = migrate_renamed_dirs(Some(&config), None, None);

    assert_eq!(outcomes[0].result, DirMigration::AlreadyThere);
    let path = settings_path(&config);
    assert_eq!(path, config.join("lensai/settings.toml"));
    assert!(SettingsStore::open(&path).is_protected("prod-payments"));
}

#[test]
fn only_an_old_settings_file_is_copied_when_the_directory_copy_did_not_run() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI.
    // The settings fallback reads the lensAI file too.
    let root = scratch("settings-only");
    let config = root.join("config");
    write(
        &config.join("lensai/settings.toml"),
        "[clusters]\nprotected = [\"prod-payments\"]\n",
    );
    let path = settings_path(&config);
    assert_eq!(path, config.join("kubecortex/settings.toml"));
    assert!(SettingsStore::open(&path).is_protected("prod-payments"));
    assert!(config.join("lensai/settings.toml").is_file());
}

#[test]
fn the_old_tools_folder_in_home_is_copied_and_kept() {
    // provenance: derived: owner, 2026-12-06, rename to KubeCortex AI. The tools lensAI installed
    // in `~/.lensai/bin` are copied to `~/.kubecortex/bin`, the folder the toolbox now uses.
    let home = scratch("home");
    write(&home.join(".lensai/bin/kubectl"), "#!/bin/sh\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exec = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(home.join(".lensai/bin/kubectl"), exec).unwrap();
    }

    let outcomes = migrate_renamed_dirs(None, None, Some(&home));

    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].result, DirMigration::Copied);
    assert_eq!(read(&home.join(".kubecortex/bin/kubectl")), "#!/bin/sh\n");
    assert!(home.join(".lensai/bin/kubectl").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(home.join(".kubecortex/bin/kubectl")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o755);
    }
}
