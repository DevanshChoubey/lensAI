use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "lens-settings-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("settings.toml")
}

#[test]
fn a_missing_file_is_the_defaults_with_no_issue() {
    // provenance: derived from the module doc and O7: a missing file means `Settings::default()`.
    let store = SettingsStore::open(&scratch("missing"));
    assert_eq!(store.settings(), Settings::default());
    assert_eq!(store.issues(), Vec::new());
}

#[test]
fn a_change_round_trips_through_the_file() {
    // provenance: derived: what `update` writes, `open` reads back, for every kind of value.
    let path = scratch("roundtrip");
    let store = SettingsStore::open(&path);
    store
        .update(|s| {
            s.theme = Theme::Dark;
            s.density = Density::Comfortable;
            s.protected.insert("prod-payments".to_owned());
            s.watch_reconnect = WatchReconnect::Secs60;
            s.assistant.provider = Some(ProviderKind::Compatible);
            s.assistant.endpoint = Some("http://127.0.0.1:11434".to_owned());
            s.assistant.model = Some("llama".to_owned());
            s.assistant.logs = LogsToModel::Off;
            s.assistant.logs_on_protected = true;
            s.lock_after = LockAfter::Hour1;
        })
        .unwrap();
    let again = SettingsStore::open(&path);
    assert_eq!(again.settings(), store.settings());
    assert_eq!(again.issues(), Vec::new());
    assert_eq!(again.settings().theme, Theme::Dark);
}

#[test]
fn unknown_keys_and_comments_survive_a_write() {
    // provenance: derived from O7: `toml_edit` keeps what this build does not know.
    let path = scratch("keep");
    std::fs::write(
        &path,
        "# my notes\n[appearance]\ntheme = \"dark\" # keep\nfuture_key = 7\n\n[other]\nx = 1\n",
    )
    .unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings().theme, Theme::Dark);
    store.update(|s| s.density = Density::Comfortable).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for kept in ["# my notes", "# keep", "future_key = 7", "[other]", "x = 1"] {
        assert!(text.contains(kept), "lost {kept:?} in {text}");
    }
    assert!(text.contains("density = \"comfortable\""));
}

#[test]
fn an_unknown_value_is_an_issue_the_default_is_used_and_it_is_not_rewritten() {
    // provenance: derived from rule A1 and the module doc: never a guess, never a silent fix.
    let path = scratch("unknown");
    std::fs::write(&path, "[appearance]\ntheme = \"solarized\"\n").unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings().theme, Theme::System);
    assert_eq!(
        store.issues(),
        vec![SettingsIssue::UnknownValue {
            key: "appearance.theme".to_owned(),
            value: "\"solarized\"".to_owned(),
        }]
    );
    store.update(|s| s.density = Density::Comfortable).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("solarized"), "{text}");
}

#[test]
fn an_unreadable_file_is_left_alone_and_updates_are_refused() {
    // provenance: derived from the module doc: a broken file is never overwritten.
    let path = scratch("broken");
    std::fs::write(&path, "this is = = not toml [").unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings(), Settings::default());
    assert!(matches!(
        store.issues().as_slice(),
        [SettingsIssue::Unreadable { .. }]
    ));
    let result = store.update(|s| s.theme = Theme::Light);
    assert!(matches!(result, Err(SettingsError::Unreadable { .. })));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "this is = = not toml ["
    );
}

#[cfg(unix)]
#[test]
fn the_file_is_written_with_mode_0600_and_no_temp_file_is_left() {
    // provenance: derived from O7 ("atomic with 0600"): owner read and write only.
    use std::os::unix::fs::PermissionsExt;
    let path = scratch("mode");
    let store = SettingsStore::open(&path);
    store.update(|s| s.theme = Theme::Light).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert!(!path.with_extension("toml.tmp").exists());
}

#[test]
fn the_file_never_holds_a_key_field() {
    // provenance: derived from rule D7: nothing in `Settings` can carry an API key, and the
    // written file names only the documented keys.
    let path = scratch("nokey");
    let store = SettingsStore::open(&path);
    store
        .update(|s| s.assistant.provider = Some(ProviderKind::Anthropic))
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.to_lowercase().contains("key"), "{text}");
}

#[test]
fn in_memory_settings_change_without_a_file() {
    // provenance: derived: `in_memory` is the fixture store, it writes nothing.
    let store = SettingsStore::in_memory(Settings::default());
    store.update(|s| s.theme = Theme::HighContrast).unwrap();
    assert_eq!(store.settings().theme, Theme::HighContrast);
}
