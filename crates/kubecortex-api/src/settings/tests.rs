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
fn compact_rows_is_off_by_default_saved_in_appearance_and_read_back() {
    // provenance: derived from Wave 19 U19 (design/mock/NOTES.md): "Compact rows (28 px)" is off
    // by default, and a saved choice comes back on the next open from `appearance.compact_rows`.
    let path = scratch("compact-rows");
    let store = SettingsStore::open(&path);
    assert!(!store.settings().compact_rows, "off by default");
    store.update(|s| s.compact_rows = true).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("compact_rows = true"), "{text}");
    let again = SettingsStore::open(&path);
    assert!(again.settings().compact_rows);
    assert_eq!(again.issues(), Vec::new());
    again.update(|s| s.compact_rows = false).unwrap();
    assert!(!SettingsStore::open(&path).settings().compact_rows);
}

#[test]
fn window_buttons_are_saved_in_appearance_and_read_back() {
    // provenance: derived from Wave 22 Y4 (design/mock/NOTES.md): the placement is persisted like
    // the other Appearance settings, under `appearance.window_buttons`, spelled by
    // `SettingValue::key`; a missing key means the platform's default (Left here: not Windows).
    let path = scratch("window-buttons");
    let store = SettingsStore::open(&path);
    assert_eq!(
        store.settings().window_buttons,
        WindowButtons::for_platform(cfg!(target_os = "windows"))
    );
    let other = match store.settings().window_buttons {
        WindowButtons::Left => WindowButtons::Right,
        WindowButtons::Right => WindowButtons::Left,
    };
    store.update(|s| s.window_buttons = other).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(&format!("window_buttons = \"{}\"", other.key())),
        "{text}"
    );
    let again = SettingsStore::open(&path);
    assert_eq!(again.settings().window_buttons, other);
    assert_eq!(again.issues(), Vec::new());
    std::fs::write(&path, "[appearance]\nwindow_buttons = \"middle\"\n").unwrap();
    let odd = SettingsStore::open(&path);
    assert_eq!(
        odd.settings().window_buttons,
        WindowButtons::platform_default()
    );
    assert_eq!(odd.issues().len(), 1);
}

#[test]
fn reduce_motion_is_saved_in_appearance_and_read_back() {
    // provenance: derived from Wave 18 owner decision 3 (docs/plans/wave-18.md): the choice is
    // persisted like the other Appearance settings, under `appearance.reduce_motion`, spelled
    // by `SettingValue::key`; a missing key means Follow system.
    let path = scratch("reduce-motion");
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings().reduce_motion, ReduceMotion::FollowSystem);
    store
        .update(|s| s.reduce_motion = ReduceMotion::Reduce)
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("reduce_motion = \"reduce\""), "{text}");
    let again = SettingsStore::open(&path);
    assert_eq!(again.settings().reduce_motion, ReduceMotion::Reduce);
    assert_eq!(again.issues(), Vec::new());
    std::fs::write(&path, "[appearance]\nreduce_motion = \"sometimes\"\n").unwrap();
    let odd = SettingsStore::open(&path);
    assert_eq!(odd.settings().reduce_motion, ReduceMotion::FollowSystem);
    assert_eq!(
        odd.issues(),
        vec![SettingsIssue::UnknownValue {
            key: "appearance.reduce_motion".to_owned(),
            value: "\"sometimes\"".to_owned(),
        }]
    );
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
fn old_assistant_and_twin_keys_survive_load_and_save() {
    // provenance: derived from O7 (unknown keys survive) and Wave 31 (the assistant and the SRE
    // twin are removed; a file an older version wrote still loads and a save keeps its tables).
    // The fixture is written by hand here: an `[assistant]` table with the keys that version
    // wrote plus one this build never knew, and a `[twin]` table with a nested one.
    let path = scratch("old-keys");
    let old = "[appearance]\ntheme = \"dark\"\n\n[assistant]\nprovider = \"compatible\"\n\
               endpoint = \"http://127.0.0.1:11434/v1\"\nmodel = \"example-large\"\n\
               temperature = 0.2\n\n[twin]\nenabled = true\n\n[twin.budget]\nper_day = 40\n";
    std::fs::write(&path, old).unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.issues(), Vec::new(), "an old file is not an error");
    assert_eq!(store.settings().theme, Theme::Dark);
    store.update(|s| s.density = Density::Comfortable).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for kept in [
        "[assistant]",
        "provider = \"compatible\"",
        "endpoint = \"http://127.0.0.1:11434/v1\"",
        "model = \"example-large\"",
        "temperature = 0.2",
        "[twin]",
        "enabled = true",
        "[twin.budget]",
        "per_day = 40",
    ] {
        assert!(text.contains(kept), "lost {kept:?} in {text}");
    }
    assert!(text.contains("density = \"comfortable\""));
    let reopened = SettingsStore::open(&path);
    assert_eq!(reopened.issues(), Vec::new());
    assert_eq!(reopened.settings().density, Density::Comfortable);
}

#[test]
fn an_unknown_value_is_an_issue_the_default_is_used_and_it_is_not_rewritten() {
    // provenance: derived from rule A1 and the module doc: never a guess, never a silent fix.
    let path = scratch("unknown");
    std::fs::write(&path, "[appearance]\ntheme = \"solarized\"\n").unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings().theme, Theme::Light);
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

#[test]
fn opening_a_file_with_an_invalid_value_leaves_its_bytes_alone() {
    // provenance: derived from the plan ("the file is not rewritten over it"): reading never
    // writes, so the bytes, comments and the bad value are exactly as the user left them.
    let path = scratch("untouched");
    let text = "# note\n[clusters]\nwatch_reconnect = \"2s\"\nprotected = [1, 2]\n";
    std::fs::write(&path, text).unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(store.settings(), Settings::default());
    let mut issues = store.issues();
    issues.sort_by_key(|i| format!("{i:?}"));
    assert_eq!(
        issues,
        vec![
            SettingsIssue::UnknownValue {
                key: "clusters.protected".to_owned(),
                value: "[1, 2]".to_owned(),
            },
            SettingsIssue::UnknownValue {
                key: "clusters.watch_reconnect".to_owned(),
                value: "\"2s\"".to_owned(),
            },
        ]
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn a_section_that_is_not_a_table_is_an_issue_and_a_write_there_is_refused() {
    // provenance: derived from rule A1: `appearance = 5` is a value this build cannot read, so it
    // is reported (not silently defaulted) and never overwritten.
    let path = scratch("nottable");
    std::fs::write(&path, "appearance = 5\n").unwrap();
    let store = SettingsStore::open(&path);
    assert_eq!(
        store.issues(),
        vec![SettingsIssue::UnknownValue {
            key: "appearance".to_owned(),
            value: "5".to_owned(),
        }]
    );
    let result = store.update(|s| s.theme = Theme::Dark);
    assert!(matches!(result, Err(SettingsError::Write { .. })));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "appearance = 5\n");
}

#[test]
fn an_edit_made_outside_the_app_survives_the_next_save() {
    // provenance: derived from O7 (unknown keys and comments survive): a save starts from the
    // file as it is now, not as it was at open.
    let path = scratch("external");
    let store = SettingsStore::open(&path);
    store.update(|s| s.theme = Theme::Dark).unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n# added by hand\n[extra]\nn = 3\n");
    std::fs::write(&path, text).unwrap();
    store.update(|s| s.density = Density::Comfortable).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    for kept in [
        "# added by hand",
        "[extra]",
        "n = 3",
        "theme = \"dark\"",
        "comfortable",
    ] {
        assert!(saved.contains(kept), "lost {kept:?} in {saved}");
    }
}

#[test]
fn a_file_fixed_by_hand_becomes_writable_again() {
    // provenance: derived from the module doc: the refusal is about the file as read; once the
    // user fixes it the next save works.
    let path = scratch("fixed");
    std::fs::write(&path, "= = [").unwrap();
    let store = SettingsStore::open(&path);
    assert!(store.update(|s| s.theme = Theme::Light).is_err());
    std::fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
    let saved = store.update(|s| s.density = Density::Comfortable).unwrap();
    assert_eq!(saved.theme, Theme::Dark);
    assert_eq!(store.issues(), Vec::new());
}

#[cfg(unix)]
#[test]
fn a_failed_write_leaves_the_old_file_and_the_old_settings() {
    // provenance: derived from the plan ("writes are atomic"): when the temp file cannot be made
    // (here its name is taken by a directory) the old file is byte-identical and the in-memory
    // settings are unchanged.
    let path = scratch("failwrite");
    std::fs::write(&path, "[appearance]\ntheme = \"dark\"\n").unwrap();
    std::fs::create_dir(path.with_extension("toml.tmp")).unwrap();
    let store = SettingsStore::open(&path);
    let result = store.update(|s| s.theme = Theme::Light);
    assert!(matches!(result, Err(SettingsError::Write { .. })));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[appearance]\ntheme = \"dark\"\n"
    );
    assert_eq!(store.settings().theme, Theme::Dark);
}

#[cfg(unix)]
#[test]
fn a_leftover_loose_temp_file_does_not_loosen_the_saved_mode() {
    // provenance: derived from O7 ("0600"): a stale temp file with mode 0644 from a crash must
    // not decide the mode of the file that replaces settings.toml.
    use std::os::unix::fs::PermissionsExt;
    let path = scratch("leftover");
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, "junk").unwrap();
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
    SettingsStore::open(&path)
        .update(|s| s.theme = Theme::Light)
        .unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert!(!tmp.exists());
}

#[test]
fn every_written_key_is_a_documented_one_and_no_secret_shaped_key_exists() {
    // provenance: derived from rule D7 and the plan's table of file keys: after writing every
    // setting, the file's keys are exactly the documented ones.
    let path = scratch("allkeys");
    let store = SettingsStore::open(&path);
    store
        .update(|s| {
            s.theme = Theme::Dark;
            s.text_size = TextSize::Large;
            s.density = Density::Comfortable;
            s.protected.insert("p".to_owned());
            s.watch_reconnect = WatchReconnect::Secs5;
            s.assistant.provider = Some(ProviderKind::OpenAi);
            s.assistant.endpoint = Some("https://example.com".to_owned());
            s.assistant.model = Some("m".to_owned());
            s.assistant.logs = LogsToModel::Off;
            s.assistant.logs_on_protected = true;
            s.lock_after = LockAfter::Never;
        })
        .unwrap();
    let doc: DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    let mut keys = Vec::new();
    for (table, item) in doc.iter() {
        for (key, _) in item.as_table().unwrap() {
            keys.push(format!("{table}.{key}"));
        }
    }
    assert_eq!(
        keys,
        [
            "appearance.theme",
            "appearance.text_size",
            "appearance.density",
            "clusters.protected",
            "clusters.watch_reconnect",
            "assistant.provider",
            "assistant.endpoint",
            "assistant.model",
            "assistant.logs",
            "assistant.logs_on_protected",
            "security.lock_after",
        ]
    );
}

#[test]
fn an_endpoint_with_credentials_is_refused_before_it_is_stored_and_the_error_hides_them() {
    // provenance: derived from rule D7 (no secret in the settings file or in an error) and the
    // plan's rule that the key lives only in the keychain: userinfo (`user:password@`) and
    // credential-like query parameters (key, api_key, token, access_token ...) are refused with
    // a typed error, the file is not created or changed, and the error text holds no part of
    // the address.
    let bad = [
        "https://alice:CANARY-PW-0001@llm.example.com/v1",
        "https://CANARY-TOKEN-0002@llm.example.com/v1",
        "https://llm.example.com/v1?key=CANARY-KEY-0003",
        "https://llm.example.com/v1?a=1&API_KEY=CANARY-KEY-0004",
        "https://llm.example.com/v1?access_token=CANARY-KEY-0005",
        "https://llm.example.com/v1?Token=CANARY-KEY-0006",
        "https://llm.example.com/v1?x-api-key=CANARY-KEY-0007",
        "llm.example.com/v1?key=CANARY-KEY-0008",
    ];
    for endpoint in bad {
        let path = scratch("creds");
        let store = SettingsStore::open(&path);
        let result = store.update(|s| s.assistant.endpoint = Some(endpoint.to_owned()));
        let Err(error) = result else {
            panic!("{endpoint} was stored");
        };
        assert!(
            matches!(error, SettingsError::EndpointHasCredentials { .. }),
            "{endpoint}: {error:?}"
        );
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains("CANARY"), "{text}");
            assert!(!text.contains("llm.example.com"), "{text}");
        }
        assert!(!path.exists(), "{endpoint} reached the file");
        assert_eq!(store.settings().assistant.endpoint, None);
    }
}

#[test]
fn an_endpoint_without_credentials_is_stored() {
    // provenance: derived from the same rule: a plain address, a port, a path and a harmless
    // query name (`keyed`, `tokens` are not credentials) are all kept as written.
    for endpoint in [
        "http://127.0.0.1:11434",
        "https://llm.example.com/v1",
        "https://llm.example.com:8443/v1?region=eu&keyed=1&tokens=2",
    ] {
        let store = SettingsStore::open(&scratch("plain"));
        store
            .update(|s| s.assistant.endpoint = Some(endpoint.to_owned()))
            .unwrap();
        assert_eq!(
            store.settings().assistant.endpoint.as_deref(),
            Some(endpoint)
        );
    }
}

#[test]
fn an_update_that_drops_a_production_context_writes_nothing() {
    // provenance: derived from rule A11 ("Turning the production flag off needs the context name
    // typed"): `update` is not that path, so the file keeps the name; only the crate's
    // typed-name path (`clear_protected`) removes it.
    let path = scratch("a11");
    std::fs::write(
        &path,
        "[clusters]\nprotected = [\"prod-payments\", \"prod-ledger\"]\n",
    )
    .unwrap();
    let store = SettingsStore::open(&path);
    let before = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        store.update(|s| {
            s.protected.remove("prod-ledger");
        }),
        Err(SettingsError::ProductionNeedsTypedName {
            context: "prod-ledger".to_owned()
        })
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    assert!(SettingsStore::open(&path).is_protected("prod-ledger"));
    store.clear_protected("prod-ledger").unwrap();
    let again = SettingsStore::open(&path);
    assert!(!again.is_protected("prod-ledger"));
    assert!(
        again.is_protected("prod-payments"),
        "only the named one is cleared"
    );
}
