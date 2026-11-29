//! `settings.toml` (Wave 7 O7): read into [`Settings`], written back with `toml_edit` so unknown
//! keys and comments survive. The API key is never here (rule D7); it lives in the keychain.
//!
//! Reading never fails: a missing file is the defaults, and an unreadable file or an unknown value
//! is a [`SettingsIssue`] with the default used (rule A1). Writing only touches keys whose typed
//! value changed, writes atomically (a temp file, then a rename) with mode 0600, and refuses when
//! the file could not be read, so a broken file is never overwritten.

use lens_core::{
    AssistantSettings, Density, LockAfter, LogsToModel, ProviderKind, SettingValue, Settings,
    SettingsIssue, TextSize, Theme, WatchReconnect,
};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use toml_edit::{Array, DocumentMut, Item, Table, value};

/// Why a settings write did not happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    /// The file could not be read or parsed, so it is left alone.
    #[error("settings.toml could not be read, so it was not changed: {reason}")]
    Unreadable {
        /// Why, for the user.
        reason: String,
    },
    /// The new file could not be written; the old one is unchanged.
    #[error("settings.toml could not be written: {reason}")]
    Write {
        /// Why, for the user.
        reason: String,
    },
}

struct State {
    settings: Settings,
    issues: Vec<SettingsIssue>,
    doc: DocumentMut,
    readable: bool,
}

/// The settings document: typed values, the issues found reading, and the write path.
pub struct SettingsStore {
    path: Option<PathBuf>,
    state: Mutex<State>,
}

impl std::fmt::Debug for SettingsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl SettingsStore {
    /// Reads `path`. Never fails: see the module doc.
    pub fn open(path: &Path) -> Self {
        let state = match std::fs::read_to_string(path) {
            Ok(text) => parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State {
                settings: Settings::default(),
                issues: Vec::new(),
                doc: DocumentMut::new(),
                readable: true,
            },
            Err(e) => unreadable(&e.to_string()),
        };
        Self {
            path: Some(path.to_owned()),
            state: Mutex::new(state),
        }
    }

    /// Settings held in memory only, for fixtures and tests: `update` changes them and writes
    /// nothing.
    pub fn in_memory(settings: Settings) -> Self {
        Self {
            path: None,
            state: Mutex::new(State {
                settings,
                issues: Vec::new(),
                doc: DocumentMut::new(),
                readable: true,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The current settings.
    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// What was not used as written when the file was read.
    pub fn issues(&self) -> Vec<SettingsIssue> {
        self.lock().issues.clone()
    }

    /// Applies `change` and writes the keys it changed.
    ///
    /// # Errors
    ///
    /// [`SettingsError::Unreadable`] when the file could not be read at open (nothing is
    /// written), [`SettingsError::Write`] when the write failed (the settings are unchanged).
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, SettingsError> {
        let mut state = self.lock();
        if !state.readable {
            let reason = state
                .issues
                .iter()
                .find_map(|i| match i {
                    SettingsIssue::Unreadable { reason } => Some(reason.clone()),
                    SettingsIssue::UnknownValue { .. } => None,
                })
                .unwrap_or_default();
            return Err(SettingsError::Unreadable { reason });
        }
        let mut next = state.settings.clone();
        change(&mut next);
        let mut doc = state.doc.clone();
        write_changes(&mut doc, &state.settings, &next)
            .map_err(|reason| SettingsError::Write { reason })?;
        if let Some(path) = &self.path {
            write_atomic(path, &doc.to_string()).map_err(|e| SettingsError::Write {
                reason: e.to_string(),
            })?;
        }
        state.doc = doc;
        state.settings = next.clone();
        Ok(next)
    }
}

fn unreadable(reason: &str) -> State {
    State {
        settings: Settings::default(),
        issues: vec![SettingsIssue::Unreadable {
            reason: reason.to_owned(),
        }],
        doc: DocumentMut::new(),
        readable: false,
    }
}

fn parse(text: &str) -> State {
    let doc = match text.parse::<DocumentMut>() {
        Ok(doc) => doc,
        Err(e) => return unreadable(&e.to_string()),
    };
    let mut issues = Vec::new();
    let d = Settings::default();
    let settings = Settings {
        theme: read_enum(&doc, "appearance", "theme", d.theme, &mut issues),
        text_size: read_enum(&doc, "appearance", "text_size", d.text_size, &mut issues),
        density: read_enum(&doc, "appearance", "density", d.density, &mut issues),
        protected: read_protected(&doc, &mut issues),
        watch_reconnect: read_enum(
            &doc,
            "clusters",
            "watch_reconnect",
            d.watch_reconnect,
            &mut issues,
        ),
        assistant: AssistantSettings {
            provider: read_provider(&doc, &mut issues),
            endpoint: read_text(&doc, "assistant", "endpoint", &mut issues),
            model: read_text(&doc, "assistant", "model", &mut issues),
            logs: read_enum(&doc, "assistant", "logs", d.assistant.logs, &mut issues),
            logs_on_protected: read_bool(&doc, "assistant", "logs_on_protected", &mut issues),
        },
        lock_after: read_enum(&doc, "security", "lock_after", d.lock_after, &mut issues),
    };
    State {
        settings,
        issues,
        doc,
        readable: true,
    }
}

fn item<'a>(doc: &'a DocumentMut, table: &str, key: &str) -> Option<&'a Item> {
    doc.get(table)?.as_table_like()?.get(key)
}

fn unknown(issues: &mut Vec<SettingsIssue>, table: &str, key: &str, found: &Item) {
    issues.push(SettingsIssue::UnknownValue {
        key: format!("{table}.{key}"),
        value: found.to_string().trim().to_owned(),
    });
}

fn read_enum<T: SettingValue>(
    doc: &DocumentMut,
    table: &str,
    key: &str,
    default: T,
    issues: &mut Vec<SettingsIssue>,
) -> T {
    let Some(found) = item(doc, table, key) else {
        return default;
    };
    if let Some(v) = found.as_str().and_then(T::from_key) {
        v
    } else {
        unknown(issues, table, key, found);
        default
    }
}

fn read_provider(doc: &DocumentMut, issues: &mut Vec<SettingsIssue>) -> Option<ProviderKind> {
    let found = item(doc, "assistant", "provider")?;
    let parsed = found.as_str().and_then(ProviderKind::from_key);
    if parsed.is_none() {
        unknown(issues, "assistant", "provider", found);
    }
    parsed
}

fn read_text(
    doc: &DocumentMut,
    table: &str,
    key: &str,
    issues: &mut Vec<SettingsIssue>,
) -> Option<String> {
    let found = item(doc, table, key)?;
    let text = found.as_str().map(str::to_owned);
    if text.is_none() {
        unknown(issues, table, key, found);
    }
    text
}

fn read_bool(doc: &DocumentMut, table: &str, key: &str, issues: &mut Vec<SettingsIssue>) -> bool {
    let Some(found) = item(doc, table, key) else {
        return false;
    };
    found.as_bool().unwrap_or_else(|| {
        unknown(issues, table, key, found);
        false
    })
}

fn read_protected(
    doc: &DocumentMut,
    issues: &mut Vec<SettingsIssue>,
) -> std::collections::BTreeSet<String> {
    let Some(found) = item(doc, "clusters", "protected") else {
        return std::collections::BTreeSet::new();
    };
    let names: Option<std::collections::BTreeSet<String>> = found
        .as_array()
        .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
    names.unwrap_or_else(|| {
        unknown(issues, "clusters", "protected", found);
        std::collections::BTreeSet::new()
    })
}

fn table_mut<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table, String> {
    if doc.get(name).is_none() {
        doc.insert(name, Item::Table(Table::new()));
    }
    doc.get_mut(name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| format!("{name} in settings.toml is not a table, so it was not changed"))
}

/// Writes `key` when `old != new`: `make` gives the new item, or `None` to remove the key.
fn set_opt<T: PartialEq>(
    doc: &mut DocumentMut,
    (table, key): (&str, &str),
    (old, new): (&T, &T),
    make: impl FnOnce(&T) -> Option<Item>,
) -> Result<(), String> {
    if old == new {
        return Ok(());
    }
    let t = table_mut(doc, table)?;
    match make(new) {
        Some(item) => {
            t.insert(key, item);
        }
        None => {
            t.remove(key);
        }
    }
    Ok(())
}

fn set<T: PartialEq>(
    doc: &mut DocumentMut,
    at: (&str, &str),
    values: (&T, &T),
    make: impl FnOnce(&T) -> Item,
) -> Result<(), String> {
    set_opt(doc, at, values, |v| Some(make(v)))
}

fn key_item<T: SettingValue>(v: &T) -> Item {
    value(v.key())
}

fn write_changes(doc: &mut DocumentMut, old: &Settings, new: &Settings) -> Result<(), String> {
    set(
        doc,
        ("appearance", "theme"),
        (&old.theme, &new.theme),
        key_item::<Theme>,
    )?;
    set(
        doc,
        ("appearance", "text_size"),
        (&old.text_size, &new.text_size),
        key_item::<TextSize>,
    )?;
    set(
        doc,
        ("appearance", "density"),
        (&old.density, &new.density),
        key_item::<Density>,
    )?;
    set(
        doc,
        ("clusters", "protected"),
        (&old.protected, &new.protected),
        |names| {
            let mut array = Array::new();
            for n in names {
                array.push(n.as_str());
            }
            value(array)
        },
    )?;
    set(
        doc,
        ("clusters", "watch_reconnect"),
        (&old.watch_reconnect, &new.watch_reconnect),
        key_item::<WatchReconnect>,
    )?;
    let (a, b) = (&old.assistant, &new.assistant);
    set_opt(
        doc,
        ("assistant", "provider"),
        (&a.provider, &b.provider),
        |p| p.map(|p| value(p.key())),
    )?;
    set_opt(
        doc,
        ("assistant", "endpoint"),
        (&a.endpoint, &b.endpoint),
        |t| t.as_ref().map(|t| value(t.as_str())),
    )?;
    set_opt(doc, ("assistant", "model"), (&a.model, &b.model), |t| {
        t.as_ref().map(|t| value(t.as_str()))
    })?;
    set(
        doc,
        ("assistant", "logs"),
        (&a.logs, &b.logs),
        key_item::<LogsToModel>,
    )?;
    set(
        doc,
        ("assistant", "logs_on_protected"),
        (&a.logs_on_protected, &b.logs_on_protected),
        |on| value(*on),
    )?;
    set(
        doc,
        ("security", "lock_after"),
        (&old.lock_after, &new.lock_after),
        key_item::<LockAfter>,
    )
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests;
