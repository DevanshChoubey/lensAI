//! The saved changes behind the Timeline and each object's History tab (Wave 40): one file per
//! context in the app's data folder, `schema_version` on the first line, then one change per line.
//! It keeps 7 days or 50 MiB per context, the oldest dropped first.
//!
//! - Only spec and status changes (and `ConfigMap` data) are kept. Events stay with the API server.
//!   A Secret change is kept as key names and value sizes in bytes; no value ever reaches this
//!   module (rule D7), and diff lines under a credential name were already masked by the recorder.
//! - A file that cannot be read (damaged, or written by another schema) is never appended to,
//!   pruned or rewritten; the store says so and the app shows one line. Only the user's "Clear
//!   history", after its confirmation, replaces it.
//! - Loading and writing do file I/O, so they run on the runtime (rule D1); what the screens read
//!   is the copy in memory.

use crate::changes_log::{ChangeKind, DiffLine};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The schema this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
/// How long a change is kept: 7 days.
pub const RETENTION: Duration = Duration::from_hours(7 * 24);
/// Most bytes kept per context: 50 MiB (our choice, to be revisited with real sizes).
pub const CAP_BYTES: u64 = 50 * 1024 * 1024;

/// One saved change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredChange {
    /// When the app saw it, in milliseconds since 1970 (UTC).
    pub at_ms: u64,
    /// The object's namespace; `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The object's kind.
    pub kind: ResourceKind,
    /// The object's name.
    pub name: String,
    /// Spec or status (a Warning event is never stored).
    pub change: ChangeKind,
    /// One line.
    pub what: String,
    /// The changed fields. For a Secret: key names and sizes only.
    pub diff: Vec<DiffLine>,
    /// The field manager that wrote the change, when known.
    pub by: Option<String>,
}

impl StoredChange {
    /// When the app saw it.
    #[must_use]
    pub fn at(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.at_ms)
    }

    /// The object this is about, in `context`.
    #[must_use]
    pub fn object(&self, context: &ContextId) -> ObjectRef {
        ObjectRef {
            context: context.clone(),
            namespace: self.namespace.clone(),
            kind: self.kind,
            name: self.name.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    schema_version: u32,
}

/// What state the file of a context is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreStatus {
    /// No data folder is known (or a test), so changes live in memory for this session only.
    SessionOnly,
    /// Read, and written as changes arrive.
    Readable,
    /// The file could not be read; it is left exactly as it is.
    Unreadable {
        /// What failed, from the failed read itself.
        reason: String,
    },
    /// The file names another schema; it is left exactly as it is.
    OtherSchema {
        /// The `schema_version` in the file.
        found: u32,
    },
}

impl StoreStatus {
    /// Whether changes can be appended.
    #[must_use]
    pub fn writable(&self) -> bool {
        match self {
            Self::SessionOnly | Self::Readable => true,
            Self::Unreadable { .. } | Self::OtherSchema { .. } => false,
        }
    }
}

/// What Settings shows about one context's saved history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryInfo {
    /// The file's state.
    pub status: StoreStatus,
    /// Bytes used by the saved changes (the file's size when it is readable).
    pub used_bytes: u64,
    /// The cap in bytes.
    pub cap_bytes: u64,
    /// The retention in whole days.
    pub retention_days: u64,
    /// The oldest saved change, if there is one.
    pub since: Option<SystemTime>,
    /// The file, `None` when nothing is persisted.
    pub path: Option<PathBuf>,
    /// How many changes are saved.
    pub changes: usize,
}

/// Why a file operation of the store failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    /// The file could not be written or removed; what was there is unchanged.
    #[error("the history file {path} could not be changed: {reason}")]
    Io {
        /// The file.
        path: String,
        /// Why, from the operating system.
        reason: String,
    },
}

/// Retention and cap; a parameter so tests need not write 50 MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Changes older than this are dropped.
    pub retention: Duration,
    /// Most bytes kept; the oldest changes go first.
    pub cap_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            retention: RETENTION,
            cap_bytes: CAP_BYTES,
        }
    }
}

#[derive(Debug)]
struct ContextStore {
    path: Option<PathBuf>,
    status: StoreStatus,
    /// Oldest first.
    rows: Vec<StoredChange>,
    bytes: u64,
}

/// The stores of every context.
#[derive(Debug, Default)]
pub struct HistoryStores {
    dir: Option<PathBuf>,
    limits: Limits,
    contexts: Mutex<BTreeMap<ContextId, ContextStore>>,
}

/// A file name for a context: the name is untrusted (`/`, `..`), so every byte outside
/// `[A-Za-z0-9_-]` becomes `%XX`.
#[must_use]
pub fn file_name(context: &ContextId) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in context.0.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out.push_str(".jsonl");
    out
}

fn line(row: &StoredChange) -> String {
    // A row of plain strings and numbers always serializes; an empty line is skipped on write.
    serde_json::to_string(row).unwrap_or_default()
}

fn header_line() -> String {
    serde_json::to_string(&Header {
        schema_version: SCHEMA_VERSION,
    })
    .unwrap_or_default()
}

fn size_of(rows: &[StoredChange]) -> u64 {
    let body: usize = rows.iter().map(|r| line(r).len() + 1).sum();
    u64::try_from(header_line().len() + 1 + body).unwrap_or(u64::MAX)
}

fn millis(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn parse(bytes: &[u8]) -> Result<Vec<StoredChange>, StoreStatus> {
    let unreadable = |reason: String| StoreStatus::Unreadable { reason };
    let text = std::str::from_utf8(bytes)
        .map_err(|_| unreadable("the file is not valid UTF-8 text".to_owned()))?;
    let mut lines = text.lines();
    let first = lines
        .next()
        .ok_or_else(|| unreadable("the file is empty, with no header line".to_owned()))?;
    let header: Header = serde_json::from_str(first)
        .map_err(|_| unreadable("the first line is not a schema header".to_owned()))?;
    if header.schema_version != SCHEMA_VERSION {
        return Err(StoreStatus::OtherSchema {
            found: header.schema_version,
        });
    }
    let mut rows = Vec::new();
    for (i, l) in lines.enumerate() {
        let row: StoredChange = serde_json::from_str(l).map_err(|_| {
            unreadable(format!(
                "line {} is not a saved change",
                i.saturating_add(2)
            ))
        })?;
        rows.push(row);
    }
    Ok(rows)
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("jsonl.tmp");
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
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn io_error(path: &Path, e: &std::io::Error) -> HistoryError {
    HistoryError::Io {
        path: path.display().to_string(),
        reason: e.to_string(),
    }
}

impl ContextStore {
    fn fresh(path: Option<PathBuf>) -> Self {
        let status = if path.is_some() {
            StoreStatus::Readable
        } else {
            StoreStatus::SessionOnly
        };
        Self {
            path,
            status,
            rows: Vec::new(),
            bytes: size_of(&[]),
        }
    }

    fn open(path: &Path) -> Self {
        let mut store = Self::fresh(Some(path.to_path_buf()));
        match std::fs::read(path) {
            Ok(bytes) => match parse(&bytes) {
                Ok(rows) => {
                    store.bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    store.rows = rows;
                }
                Err(status) => store.status = status,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                store.status = StoreStatus::Unreadable {
                    reason: e.to_string(),
                };
            }
        }
        store
    }

    /// Drops what is past retention or over the cap; true when something was dropped.
    fn prune(&mut self, now: SystemTime, limits: Limits) -> bool {
        let before = self.rows.len();
        let cutoff = millis(now)
            .saturating_sub(u64::try_from(limits.retention.as_millis()).unwrap_or(u64::MAX));
        self.rows.retain(|r| r.at_ms >= cutoff);
        let mut size = size_of(&self.rows);
        let mut drop_n = 0;
        while size > limits.cap_bytes && drop_n < self.rows.len() {
            size = size.saturating_sub(
                self.rows
                    .get(drop_n)
                    .map_or(0, |r| u64::try_from(line(r).len() + 1).unwrap_or(0)),
            );
            drop_n += 1;
        }
        self.rows.drain(..drop_n);
        self.bytes = size_of(&self.rows);
        self.rows.len() != before
    }

    fn rewrite(&self) -> Result<(), HistoryError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let mut text = header_line();
        text.push('\n');
        for r in &self.rows {
            text.push_str(&line(r));
            text.push('\n');
        }
        write_atomic(path, &text).map_err(|e| io_error(path, &e))
    }

    fn append(
        &mut self,
        rows: Vec<StoredChange>,
        now: SystemTime,
        limits: Limits,
    ) -> Result<(), HistoryError> {
        use std::io::Write;
        if !self.status.writable() || rows.is_empty() {
            return Ok(());
        }
        let mut text = String::new();
        let exists = self.path.as_ref().is_some_and(|p| p.exists());
        if !exists {
            text.push_str(&header_line());
            text.push('\n');
        }
        for r in &rows {
            text.push_str(&line(r));
            text.push('\n');
        }
        self.rows.extend(rows);
        if self.prune(now, limits) {
            return self.rewrite();
        }
        self.bytes = size_of(&self.rows);
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_error(path, &e))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| io_error(path, &e))
    }
}

impl HistoryStores {
    /// Stores under `dir` (`None`: memory only), with the default limits.
    #[must_use]
    pub fn new(dir: Option<PathBuf>, limits: Limits) -> Self {
        Self {
            dir,
            limits,
            contexts: Mutex::default(),
        }
    }

    /// The folder the files are in; `None` when nothing is persisted.
    #[must_use]
    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.clone()
    }

    /// The limits in force.
    #[must_use]
    pub fn limits(&self) -> Limits {
        self.limits
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, BTreeMap<ContextId, ContextStore>> {
        self.contexts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the file of `context` when it has not been read yet (file I/O).
    pub fn ensure_loaded(&self, context: &ContextId, now: SystemTime) {
        let mut all = self.guard();
        if all.contains_key(context) {
            return;
        }
        let path = self.dir.as_ref().map(|d| d.join(file_name(context)));
        let mut store = path
            .as_deref()
            .map_or_else(|| ContextStore::fresh(None), ContextStore::open);
        if store.status == StoreStatus::Readable && store.prune(now, self.limits) {
            // A write that fails leaves the old file; the rows in memory are still right.
            let _ = store.rewrite();
        }
        all.insert(context.clone(), store);
    }

    /// Whether the store of `context` has been read.
    #[must_use]
    pub fn is_loaded(&self, context: &ContextId) -> bool {
        self.guard().contains_key(context)
    }

    /// Saves `rows` (file I/O). A store that cannot be read is left as it is.
    ///
    /// # Errors
    ///
    /// [`HistoryError::Io`] when the file could not be written.
    pub fn append(
        &self,
        context: &ContextId,
        now: SystemTime,
        rows: Vec<StoredChange>,
    ) -> Result<(), HistoryError> {
        self.ensure_loaded(context, now);
        let mut all = self.guard();
        match all.get_mut(context) {
            Some(store) => store.append(rows, now, self.limits),
            None => Ok(()),
        }
    }

    /// Replaces the store of `context` with an empty one, whatever it held (file I/O). Only the
    /// user's confirmed "Clear history" calls this.
    ///
    /// # Errors
    ///
    /// [`HistoryError::Io`] when the old file could not be replaced; nothing changes then.
    pub fn clear(&self, context: &ContextId) -> Result<(), HistoryError> {
        let path = self.dir.as_ref().map(|d| d.join(file_name(context)));
        let store = ContextStore::fresh(path);
        if store.path.is_some() {
            store.rewrite()?;
        }
        self.guard().insert(context.clone(), store);
        Ok(())
    }

    /// The saved changes of `context` that `keep` accepts, newest first. Memory only.
    #[must_use]
    pub fn rows(
        &self,
        context: &ContextId,
        keep: impl Fn(&StoredChange) -> bool,
    ) -> Vec<StoredChange> {
        self.guard().get(context).map_or_else(Vec::new, |s| {
            s.rows.iter().rev().filter(|r| keep(r)).cloned().collect()
        })
    }

    /// The state of the store of `context`; `None` until it has been read. Memory only.
    #[must_use]
    pub fn status(&self, context: &ContextId) -> Option<StoreStatus> {
        self.guard().get(context).map(|s| s.status.clone())
    }

    /// What Settings shows; `None` until the store has been read. Memory only.
    #[must_use]
    pub fn info(&self, context: &ContextId) -> Option<HistoryInfo> {
        self.guard().get(context).map(|s| HistoryInfo {
            status: s.status.clone(),
            used_bytes: s.bytes,
            cap_bytes: self.limits.cap_bytes,
            retention_days: self.limits.retention.as_secs() / 86_400,
            since: s.rows.first().map(StoredChange::at),
            path: s.path.clone(),
            changes: s.rows.len(),
        })
    }
}

#[cfg(test)]
mod tests;
