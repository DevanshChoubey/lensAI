//! `[sre_triage]` in `settings.toml` (Wave 33): the command the SRE agent asks whether an issue
//! matters, and how it runs. Written only for keys that changed; keys this build does not know
//! stay in the file.
//!
//! ```toml
//! [sre_triage]
//! preset = "claude-code"     # claude-code | codex | gemini | ollama | custom
//! model = "llama3"           # ollama only
//! custom_command = ["my-tool", "--flag"]
//! timeout_secs = 120
//! runs_per_hour = 20
//! ```

use kubecortex_core::{SettingValue, SettingsIssue, SreTriageSettings, TriagePreset};
use toml_edit::{Array, DocumentMut, value};

/// The table's name.
pub(super) const TABLE: &str = "sre_triage";

fn int_in(
    doc: &DocumentMut,
    key: &str,
    range: &std::ops::RangeInclusive<u32>,
    default: u32,
    issues: &mut Vec<SettingsIssue>,
) -> u32 {
    let Some(found) = super::item(doc, TABLE, key) else {
        return default;
    };
    match found
        .as_integer()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| range.contains(n))
    {
        Some(n) => n,
        None => {
            super::unknown(issues, TABLE, key, found);
            default
        }
    }
}

/// Reads the table; a value this build cannot use is an issue and the default stands.
pub(super) fn read(doc: &DocumentMut, issues: &mut Vec<SettingsIssue>) -> SreTriageSettings {
    let d = SreTriageSettings::default();
    let preset = super::item(doc, TABLE, "preset").and_then(|found| {
        let parsed = found.as_str().and_then(TriagePreset::from_key);
        if parsed.is_none() {
            super::unknown(issues, TABLE, "preset", found);
        }
        parsed
    });
    let custom_command = match super::item(doc, TABLE, "custom_command") {
        None => Vec::new(),
        Some(found) => {
            let list: Option<Vec<String>> = found
                .as_array()
                .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
            list.unwrap_or_else(|| {
                super::unknown(issues, TABLE, "custom_command", found);
                Vec::new()
            })
        }
    };
    SreTriageSettings {
        preset,
        model: super::read_text(doc, TABLE, "model", issues),
        custom_command,
        timeout_secs: int_in(
            doc,
            "timeout_secs",
            &SreTriageSettings::TIMEOUT_SECS,
            d.timeout_secs,
            issues,
        ),
        runs_per_hour: int_in(
            doc,
            "runs_per_hour",
            &SreTriageSettings::RUNS_PER_HOUR,
            d.runs_per_hour,
            issues,
        ),
    }
}

/// Writes the keys that changed. A key back at its default is written as such, not removed, so
/// the file says what the user chose.
pub(super) fn write(
    doc: &mut DocumentMut,
    old: &SreTriageSettings,
    new: &SreTriageSettings,
) -> Result<(), String> {
    super::set_opt(doc, (TABLE, "preset"), (&old.preset, &new.preset), |p| {
        p.map(|p| value(p.key()))
    })?;
    super::set_opt(doc, (TABLE, "model"), (&old.model, &new.model), |m| {
        m.as_ref().map(|m| value(m.as_str()))
    })?;
    super::set_opt(
        doc,
        (TABLE, "custom_command"),
        (&old.custom_command, &new.custom_command),
        |c| {
            (!c.is_empty()).then(|| {
                let list: Array = c.iter().map(String::as_str).collect();
                value(list)
            })
        },
    )?;
    super::set(
        doc,
        (TABLE, "timeout_secs"),
        (&old.timeout_secs, &new.timeout_secs),
        |n| value(i64::from(*n)),
    )?;
    super::set(
        doc,
        (TABLE, "runs_per_hour"),
        (&old.runs_per_hour, &new.runs_per_hour),
        |n| value(i64::from(*n)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the format in this module's doc, the design's section 6
    //! ("Triage command: a preset or a custom command", "runs per hour", default 20) and
    //! section 3 (limits, each run has a timeout).
    use crate::SettingsStore;
    use kubecortex_core::{SettingsIssue, SreTriageSettings, TriagePreset};

    fn reopen(path: &std::path::Path) -> SettingsStore {
        SettingsStore::open(path)
    }

    #[test]
    fn nothing_chosen_is_the_defaults_with_no_preset() {
        let dir = tempfile::tempdir().unwrap();
        let store = reopen(&dir.path().join("settings.toml"));
        let s = store.settings().sre_triage;
        assert_eq!(s.preset, None);
        assert_eq!(s.runs_per_hour, 20);
        assert_eq!(s.timeout_secs, 120);
        assert!(s.custom_command.is_empty());
    }

    #[test]
    fn the_choice_is_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let chosen = SreTriageSettings {
            preset: Some(TriagePreset::Custom),
            model: Some("llama3".to_owned()),
            custom_command: vec!["my-tool".to_owned(), "--flag".to_owned()],
            timeout_secs: 45,
            runs_per_hour: 7,
        };
        reopen(&path)
            .update(|s| s.sre_triage = chosen.clone())
            .unwrap();
        assert_eq!(reopen(&path).settings().sre_triage, chosen);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("preset = \"custom\""), "{text}");
        assert!(
            text.contains("custom_command = [\"my-tool\", \"--flag\"]"),
            "{text}"
        );
    }

    #[test]
    fn every_preset_round_trips_by_its_file_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        for (spelling, preset) in [
            ("claude-code", TriagePreset::ClaudeCode),
            ("codex", TriagePreset::Codex),
            ("gemini", TriagePreset::Gemini),
            ("ollama", TriagePreset::Ollama),
            ("custom", TriagePreset::Custom),
        ] {
            std::fs::write(&path, format!("[sre_triage]\npreset = \"{spelling}\"\n")).unwrap();
            assert_eq!(reopen(&path).settings().sre_triage.preset, Some(preset));
        }
    }

    #[test]
    fn keys_this_build_does_not_know_and_comments_survive_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "# mine\n[sre_triage]\npreset = \"codex\"\nfuture_key = 3 # keep\n\n[elsewhere]\nx = 1\n",
        )
        .unwrap();
        reopen(&path)
            .update(|s| s.sre_triage.runs_per_hour = 9)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("future_key = 3 # keep"), "{text}");
        assert!(text.contains("# mine"), "{text}");
        assert!(text.contains("[elsewhere]"), "{text}");
        assert!(text.contains("runs_per_hour = 9"), "{text}");
        assert_eq!(
            reopen(&path).settings().sre_triage.preset,
            Some(TriagePreset::Codex)
        );
    }

    #[test]
    fn values_out_of_range_or_unknown_are_reported_and_the_default_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            "[sre_triage]\npreset = \"mystery\"\nruns_per_hour = 0\ntimeout_secs = 99999\n\
             custom_command = [1, 2]\nmodel = 7\n",
        )
        .unwrap();
        let store = reopen(&path);
        assert_eq!(store.settings().sre_triage, SreTriageSettings::default());
        let mut keys: Vec<String> = store
            .issues()
            .into_iter()
            .map(|i| match i {
                SettingsIssue::UnknownValue { key, .. } => key,
                SettingsIssue::Unreadable { reason } => reason,
            })
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "sre_triage.custom_command",
                "sre_triage.model",
                "sre_triage.preset",
                "sre_triage.runs_per_hour",
                "sre_triage.timeout_secs",
            ]
        );
    }

    #[test]
    fn a_non_table_is_reported_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "sre_triage = 5\n").unwrap();
        let store = reopen(&path);
        assert_eq!(store.settings().sre_triage, SreTriageSettings::default());
        assert_eq!(store.issues().len(), 1);
    }
}
