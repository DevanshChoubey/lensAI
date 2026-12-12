//! `settings.toml` (Wave 7 O7): read into [`Settings`], written back with `toml_edit` so unknown
//! keys and comments survive. The API key is never here (rule D7); it lives in the keychain.
//!
//! Reading never fails: a missing file is the defaults, and an unreadable file or an unknown value
//! is a [`SettingsIssue`] with the default used (rule A1). Writing only touches keys whose typed
//! value changed, writes atomically (a temp file, then a rename) with mode 0600, and refuses when
//! the file could not be read, so a broken file is never overwritten.

mod ai_cli_tools;
mod check_skips;
mod metrics_source;
mod migrate;
mod pods_columns;
mod problems_seen;
mod rename_dirs;
mod sre_triage;
mod web;

pub use migrate::{CONFIG_DIR_NAME, LEGACY_CONFIG_DIR_NAME, open_audit_log, settings_path};
pub use rename_dirs::{
    APP_ID_DIR_NAME, DirMigration, DirOutcome, migrate_dir, migrate_renamed_dirs,
};

use kubecortex_core::{
    AssistantSettings, Density, LockAfter, LogsToModel, ProviderKind, ReduceMotion, SettingValue,
    Settings, SettingsIssue, TextSize, Theme, WatchReconnect, WindowButtons,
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
    /// The assistant endpoint address carries a credential, so it was not stored (rule D7: the
    /// key lives only in the keychain). Carries no part of the address.
    #[error(
        "the endpoint address has {what} in it, so it was not saved: keep keys in the keychain"
    )]
    EndpointHasCredentials {
        /// What was found, in a fixed phrase.
        what: &'static str,
    },
    /// The change would drop `context` from the production list (rule A11). That needs the
    /// context's name typed, through `Api::turn_off_production`; nothing was written.
    #[error("{context} is production: type its name to turn production off; nothing was changed")]
    ProductionNeedsTypedName {
        /// The context the change would have dropped.
        context: String,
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
        Self {
            path: Some(path.to_owned()),
            state: Mutex::new(load(path)),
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

    /// Whether `context` is in the file's protected list (read by the confirmation gate).
    pub fn is_protected(&self, context: &str) -> bool {
        self.lock().settings.is_protected(context)
    }

    /// What was not used as written when the file was read.
    pub fn issues(&self) -> Vec<SettingsIssue> {
        self.lock().issues.clone()
    }

    /// Applies `change` and writes the keys it changed. The file is read again first, so an edit
    /// made outside the app since the last read is kept (and a file fixed by hand becomes
    /// writable again).
    ///
    /// # Errors
    ///
    /// [`SettingsError::Unreadable`] when the file could not be read at open (nothing is
    /// written), [`SettingsError::Write`] when the write failed (the settings are unchanged),
    /// [`SettingsError::ProductionNeedsTypedName`] when the change would drop a context from
    /// the production list (rule A11: only `Api::turn_off_production` does that).
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, SettingsError> {
        self.write(change, None)
    }

    /// Drops `context` from the production list. Only the typed-name path
    /// (`Api::turn_off_production`) calls it (rule A11).
    pub(crate) fn clear_protected(&self, context: &str) -> Result<Settings, SettingsError> {
        self.write(
            |s| {
                s.protected.remove(context);
            },
            Some(context),
        )
    }

    /// `update`, letting the change drop `cleared` (and nothing else) from the production list.
    fn write(
        &self,
        change: impl FnOnce(&mut Settings),
        cleared: Option<&str>,
    ) -> Result<Settings, SettingsError> {
        let mut state = self.lock();
        if let Some(path) = &self.path {
            *state = load(path);
        }
        if !state.readable {
            return Err(unreadable_error(&state));
        }
        let mut next = state.settings.clone();
        change(&mut next);
        if let Some(dropped) = state
            .settings
            .protected
            .iter()
            .find(|name| !next.protected.contains(*name) && Some(name.as_str()) != cleared)
        {
            return Err(SettingsError::ProductionNeedsTypedName {
                context: dropped.clone(),
            });
        }
        let endpoint = &next.assistant.endpoint;
        if *endpoint != state.settings.assistant.endpoint
            && let Some(what) = endpoint.as_deref().and_then(credential_in)
        {
            return Err(SettingsError::EndpointHasCredentials { what });
        }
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

/// What credential an endpoint address carries, if any: user info before the host, or a query
/// parameter whose name says it is a key, token, secret or password. Never returns the text.
fn credential_in(endpoint: &str) -> Option<&'static str> {
    let without_fragment = endpoint.split('#').next().unwrap_or_default();
    let (before_query, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let rest = before_query
        .split_once("://")
        .map_or(before_query, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Some("a user name or password");
    }
    query
        .split(['&', ';'])
        .filter_map(|pair| pair.split('=').next())
        .any(|name| is_credential_name(&percent_decode(name)))
        .then_some("a key or token")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |at: usize| bytes.get(at).and_then(|c| char::from(*c).to_digit(16));
        if let (b'%', Some(hi), Some(lo)) = (b, hex(i + 1), hex(i + 2)) {
            out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whole query-parameter names that carry a credential (lower case, `-` read as `_`).
const EXACT: [&str; 12] = [
    "key",
    "apikey",
    "token",
    "auth",
    "authorization",
    "password",
    "passwd",
    "pwd",
    "secret",
    "sig",
    "signature",
    "bearer",
];

fn is_credential_name(name: &str) -> bool {
    let n: String = name
        .trim()
        .chars()
        .map(|c| {
            if c == '-' {
                '_'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    EXACT.contains(&n.as_str())
        || ["_key", "_token", "_secret", "_password"]
            .iter()
            .any(|suffix| n.ends_with(suffix))
}

/// The error a write gives on a file that could not be read at open.
fn unreadable_error(state: &State) -> SettingsError {
    let reason = state
        .issues
        .iter()
        .find_map(|i| match i {
            SettingsIssue::Unreadable { reason } => Some(reason.clone()),
            SettingsIssue::UnknownValue { .. } => None,
        })
        .unwrap_or_default();
    SettingsError::Unreadable { reason }
}

fn load(path: &Path) -> State {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => State {
            settings: Settings::default(),
            issues: Vec::new(),
            doc: DocumentMut::new(),
            readable: true,
        },
        Err(e) => unreadable(&e.to_string()),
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
    for table in [
        "appearance",
        "clusters",
        "assistant",
        "security",
        metrics_source::TABLE,
        pods_columns::TABLE,
        problems_seen::TABLE,
        check_skips::TABLE,
        sre_triage::TABLE,
        web::UPDATES,
    ] {
        if let Some(found) = doc.get(table).filter(|i| i.as_table_like().is_none()) {
            unknown(&mut issues, table, "", found);
        }
    }
    let d = Settings::default();
    let (update_check, update_last_checked) = web::read_updates(&doc, &mut issues);
    let settings = Settings {
        theme: read_enum(&doc, "appearance", "theme", d.theme, &mut issues),
        text_size: read_enum(&doc, "appearance", "text_size", d.text_size, &mut issues),
        density: read_enum(&doc, "appearance", "density", d.density, &mut issues),
        compact_rows: read_bool(&doc, "appearance", "compact_rows", &mut issues),
        reduce_motion: read_enum(
            &doc,
            "appearance",
            "reduce_motion",
            d.reduce_motion,
            &mut issues,
        ),
        window_buttons: read_enum(
            &doc,
            "appearance",
            "window_buttons",
            d.window_buttons,
            &mut issues,
        ),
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
        metrics_sources: metrics_source::read(&doc, &mut issues),
        pods_columns: pods_columns::read(&doc, &mut issues),
        problems_seen: problems_seen::read(&doc, &mut issues),
        check_skips: check_skips::read(&doc, &mut issues),
        ai_cli_tools: ai_cli_tools::read(&doc, &mut issues),
        sre_triage: sre_triage::read(&doc, &mut issues),
        update_check,
        update_last_checked,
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
        key: if key.is_empty() {
            table.to_owned()
        } else {
            format!("{table}.{key}")
        },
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

/// The `[appearance]` keys.
fn write_appearance(doc: &mut DocumentMut, old: &Settings, new: &Settings) -> Result<(), String> {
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
        ("appearance", "compact_rows"),
        (&old.compact_rows, &new.compact_rows),
        |on| value(*on),
    )?;
    set(
        doc,
        ("appearance", "reduce_motion"),
        (&old.reduce_motion, &new.reduce_motion),
        key_item::<ReduceMotion>,
    )?;
    set(
        doc,
        ("appearance", "window_buttons"),
        (&old.window_buttons, &new.window_buttons),
        key_item::<WindowButtons>,
    )?;
    Ok(())
}

fn write_changes(doc: &mut DocumentMut, old: &Settings, new: &Settings) -> Result<(), String> {
    write_appearance(doc, old, new)?;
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
    )?;
    metrics_source::write(doc, &old.metrics_sources, &new.metrics_sources)?;
    pods_columns::write(doc, &old.pods_columns, &new.pods_columns)?;
    problems_seen::write(doc, &old.problems_seen, &new.problems_seen)?;
    check_skips::write(doc, &old.check_skips, &new.check_skips)?;
    ai_cli_tools::write(doc, &old.ai_cli_tools, &new.ai_cli_tools);
    sre_triage::write(doc, &old.sre_triage, &new.sre_triage)?;
    web::write(doc, old, new)?;
    Ok(())
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    // A leftover temp file from a crash keeps its old mode when reopened, so start clean.
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let done = written.and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        // Best effort: the old file is intact whatever happens to the temp file.
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_metrics_source;
