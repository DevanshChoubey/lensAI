//! `TwinStore`: the twin's files (`incidents.json`, `findings.json`, `memory.json`, `budget.json`,
//! `activity.jsonl` and `heartbeat`), each with a `schema_version`. Written only here, atomically
//! and 0600. A file that cannot be read becomes a [`TwinIssue`] and is **not** overwritten; a file
//! from a newer schema is refused the same way (rule A1: never guess at what a file meant).
//!
//! Step 0 freezes the shape and the guarantees. The runner (task B8) decides when to write.

use kubecortex_core::{ActivityEntry, Finding, Incident, MemorySnapshot, TwinError, TwinIssue};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The schema every file is written with.
pub const SCHEMA_VERSION: u32 = 1;

const INCIDENTS: &str = "incidents.json";
const FINDINGS: &str = "findings.json";
const MEMORY: &str = "memory.json";
const ACTIVITY: &str = "activity.jsonl";
const HEARTBEAT: &str = "heartbeat";

#[derive(Serialize)]
struct Out<'a, T: Serialize> {
    schema_version: u32,
    items: &'a T,
}

#[derive(Deserialize)]
struct In<T> {
    items: T,
}

/// Just the version, read first: a newer file may hold items this version cannot parse, and the
/// answer must still be "newer schema", not "not valid".
#[derive(Deserialize)]
struct Versioned {
    schema_version: u32,
}

/// What `open` found.
#[derive(Debug, Default)]
pub struct Loaded {
    /// Stored incidents.
    pub incidents: Vec<Incident>,
    /// Stored findings.
    pub findings: Vec<Finding>,
    /// Stored memory.
    pub memory: MemorySnapshot,
    /// Stored activity, oldest first.
    pub activity: Vec<ActivityEntry>,
    /// Files that could not be used. They are left as they are.
    pub issues: Vec<TwinIssue>,
}

/// The twin's directory.
#[derive(Debug)]
pub struct TwinStore {
    dir: PathBuf,
    /// Files that must not be overwritten because they could not be read.
    blocked: BTreeSet<&'static str>,
}

fn store_error(file: &str, e: &std::io::Error) -> TwinError {
    TwinError::Store {
        reason: format!("{file}: {}", e.kind()),
    }
}

impl TwinStore {
    /// Opens (creating it) the store in `dir` and reads every file. A missing file is empty, not
    /// an issue. Returns what was read; the issues are also kept, so the same files are never
    /// written over.
    ///
    /// # Errors
    ///
    /// [`TwinError::Store`] when the directory cannot be created.
    pub fn open(dir: &Path) -> Result<(Self, Loaded), TwinError> {
        std::fs::create_dir_all(dir).map_err(|e| store_error("directory", &e))?;
        let mut store = Self {
            dir: dir.to_path_buf(),
            blocked: BTreeSet::new(),
        };
        let mut loaded = Loaded::default();
        loaded.incidents = store.read(INCIDENTS, &mut loaded.issues);
        loaded.findings = store.read(FINDINGS, &mut loaded.issues);
        loaded.memory = store.read(MEMORY, &mut loaded.issues);
        loaded.activity = store.read_activity(&mut loaded.issues);
        Ok((store, loaded))
    }

    fn block(&mut self, file: &'static str, reason: String, issues: &mut Vec<TwinIssue>) {
        self.blocked.insert(file);
        issues.push(TwinIssue {
            file: file.to_owned(),
            reason,
        });
    }

    fn read<T: DeserializeOwned + Default>(
        &mut self,
        file: &'static str,
        issues: &mut Vec<TwinIssue>,
    ) -> T {
        let text = match std::fs::read_to_string(self.dir.join(file)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
            Err(e) => {
                self.block(file, format!("could not be read ({})", e.kind()), issues);
                return T::default();
            }
        };
        let Ok(Versioned { schema_version }) = serde_json::from_str::<Versioned>(&text) else {
            self.block(file, "is not valid, so it was not used".to_owned(), issues);
            return T::default();
        };
        if schema_version != SCHEMA_VERSION {
            let reason = format!(
                "schema version {schema_version} is not one this version reads ({SCHEMA_VERSION})"
            );
            self.block(file, reason, issues);
            return T::default();
        }
        if let Ok(parsed) = serde_json::from_str::<In<T>>(&text) {
            parsed.items
        } else {
            self.block(file, "is not valid, so it was not used".to_owned(), issues);
            T::default()
        }
    }

    fn read_activity(&mut self, issues: &mut Vec<TwinIssue>) -> Vec<ActivityEntry> {
        let text = match std::fs::read_to_string(self.dir.join(ACTIVITY)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                self.block(
                    ACTIVITY,
                    format!("could not be read ({})", e.kind()),
                    issues,
                );
                return Vec::new();
            }
        };
        let parsed: Result<Vec<ActivityEntry>, _> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect();
        parsed.unwrap_or_else(|_| {
            self.block(
                ACTIVITY,
                "is not valid, so it was not used".to_owned(),
                issues,
            );
            Vec::new()
        })
    }

    fn write<T: Serialize>(&self, file: &'static str, items: &T) -> Result<(), TwinError> {
        if self.blocked.contains(file) {
            return Err(TwinError::Store {
                reason: format!("{file} could not be read, so it is not overwritten"),
            });
        }
        let text = serde_json::to_string(&Out {
            schema_version: SCHEMA_VERSION,
            items,
        })
        .map_err(|_| TwinError::Store {
            reason: format!("{file} could not be written"),
        })?;
        write_atomic(&self.dir.join(file), &text).map_err(|e| store_error(file, &e))
    }

    /// Replaces `incidents.json`.
    ///
    /// # Errors
    ///
    /// [`TwinError::Store`] when the file was unreadable at open (it is left alone) or the write
    /// fails.
    pub fn save_incidents(&self, incidents: &[Incident]) -> Result<(), TwinError> {
        self.write(INCIDENTS, &incidents)
    }

    /// Replaces `findings.json`.
    ///
    /// # Errors
    ///
    /// As [`TwinStore::save_incidents`].
    pub fn save_findings(&self, findings: &[Finding]) -> Result<(), TwinError> {
        self.write(FINDINGS, &findings)
    }

    /// Replaces `memory.json`. Forget goes through here: nothing of a forgotten item remains.
    ///
    /// # Errors
    ///
    /// As [`TwinStore::save_incidents`].
    pub fn save_memory(&self, memory: &MemorySnapshot) -> Result<(), TwinError> {
        self.write(MEMORY, memory)
    }

    /// Rewrites `activity.jsonl` (one entry per line, oldest first).
    ///
    /// # Errors
    ///
    /// As [`TwinStore::save_incidents`].
    pub fn save_activity(&self, entries: &[ActivityEntry]) -> Result<(), TwinError> {
        if self.blocked.contains(ACTIVITY) {
            return Err(TwinError::Store {
                reason: format!("{ACTIVITY} could not be read, so it is not overwritten"),
            });
        }
        let mut text = String::new();
        for entry in entries {
            let line = serde_json::to_string(entry).map_err(|_| TwinError::Store {
                reason: format!("{ACTIVITY} could not be written"),
            })?;
            text.push_str(&line);
            text.push('\n');
        }
        write_atomic(&self.dir.join(ACTIVITY), &text).map_err(|e| store_error(ACTIVITY, &e))
    }

    /// Writes the heartbeat: the time the app was last known to be running (every 60 s).
    ///
    /// # Errors
    ///
    /// [`TwinError::Store`] when the write fails.
    pub fn beat(&self, now: SystemTime) -> Result<(), TwinError> {
        let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        write_atomic(&self.dir.join(HEARTBEAT), &seconds.to_string())
            .map_err(|e| store_error(HEARTBEAT, &e))
    }

    /// The last heartbeat, if there is a readable one. After a crash this is where the gap
    /// starts, stated as "at least".
    pub fn last_beat(&self) -> Option<SystemTime> {
        let text = std::fs::read_to_string(self.dir.join(HEARTBEAT)).ok()?;
        let seconds: u64 = text.trim().parse().ok()?;
        Some(UNIX_EPOCH + Duration::from_secs(seconds))
    }

    /// The directory, for tests that read the files back.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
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
