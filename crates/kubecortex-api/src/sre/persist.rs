//! The SRE agent's files: `sre-issues.json` (issues and mute rules) and `sre-agent.json` (what
//! the agent was doing when the app closed). Each carries a `schema_version`; written only here,
//! atomically and 0600 (ported from the removed twin's store). A file that cannot be read, or
//! comes from a newer schema, is reported and **not** overwritten (rule A1: never guess at what
//! a file meant). Whether to resume at launch is decided by [`resume_plan`] (owner decision
//! 2026-12-09: "Yes, resume automatically").

use super::book::IssueBook;
use kubecortex_core::ContextId;
use kubecortex_core::sre::{Issue, MuteRule};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The schema every file is written with.
/// Version 2 adds `triage` and `explain` to issues (Wave 33). Version 1 files read as they are
/// (the new fields default), and the next write makes them version 2, which an older build
/// refuses instead of silently dropping the new fields.
pub const SCHEMA_VERSION: u32 = 2;

/// The oldest schema this build still reads.
const OLDEST_READABLE: u32 = 1;

const ISSUES: &str = "sre-issues.json";
const AGENT: &str = "sre-agent.json";

/// Why a store call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// The directory or a file could not be written.
    #[error("the SRE agent's {file} could not be written ({kind})")]
    Write {
        /// The file.
        file: String,
        /// The kind of I/O error.
        kind: String,
    },
    /// The file could not be read at open, so it is left alone.
    #[error("{file} could not be read at start, so it is not overwritten")]
    Blocked {
        /// The file.
        file: String,
    },
}

/// What the agent was doing when the app last closed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentState {
    /// Whether the agent was on.
    pub running: bool,
    /// The contexts the user chose to watch (default: none).
    pub watched: Vec<ContextId>,
    /// Whether triage was on.
    pub triage: bool,
    /// When the user paused the agent; `None` while it is not paused. Files written before
    /// Wave 34 read as `None`.
    #[serde(default)]
    pub paused_at: Option<std::time::SystemTime>,
}

/// What to start at launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resume {
    /// The contexts to watch, sorted; empty when the agent was off or watched none.
    pub watch: Vec<ContextId>,
    /// Whether to triage (only ever true while watching).
    pub triage: bool,
}

/// What to resume at launch: if the agent was on, its chosen contexts, and triage if that was on.
/// A context that no longer exists is the caller's to drop (it says so; nothing is contacted
/// for it). An agent that was off resumes nothing, and starting the app contacts no cluster
/// (design, Owner questions; rule D6).
pub fn resume_plan(state: &AgentState) -> Resume {
    if !state.running {
        return Resume::default();
    }
    let watch: BTreeSet<ContextId> = state.watched.iter().cloned().collect();
    let watch: Vec<ContextId> = watch.into_iter().collect();
    Resume {
        triage: state.triage && !watch.is_empty(),
        watch,
    }
}

#[derive(Serialize)]
struct Out<'a, T: Serialize> {
    schema_version: u32,
    items: &'a T,
}

#[derive(Deserialize)]
struct In<T> {
    items: T,
}

#[derive(Deserialize)]
struct Versioned {
    schema_version: u32,
}

#[derive(Serialize, Deserialize, Default)]
struct IssueFile {
    issues: Vec<Issue>,
    mutes: Vec<MuteRule>,
}

/// What `open` found.
#[derive(Debug, Default)]
pub struct Loaded {
    /// The stored issues and mute rules.
    pub book: IssueBook,
    /// The stored agent state.
    pub agent: AgentState,
    /// Files that could not be used, as `(file, reason)`. They are left as they are.
    pub problems: Vec<(String, String)>,
}

/// The agent's directory.
#[derive(Debug)]
pub struct SreStore {
    dir: PathBuf,
    blocked: BTreeSet<&'static str>,
}

impl SreStore {
    /// Opens (creating it) the store in `dir` and reads both files. A missing file is empty.
    ///
    /// # Errors
    ///
    /// [`StoreError::Write`] when the directory cannot be created.
    pub fn open(dir: &Path) -> Result<(Self, Loaded), StoreError> {
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Write {
            file: "directory".to_owned(),
            kind: format!("{:?}", e.kind()),
        })?;
        let mut store = Self {
            dir: dir.to_path_buf(),
            blocked: BTreeSet::new(),
        };
        let mut loaded = Loaded::default();
        let file: IssueFile = store.read(ISSUES, &mut loaded.problems);
        loaded.book = IssueBook::from_parts(file.issues, file.mutes);
        loaded.agent = store.read(AGENT, &mut loaded.problems);
        Ok((store, loaded))
    }

    fn read<T: DeserializeOwned + Default>(
        &mut self,
        file: &'static str,
        problems: &mut Vec<(String, String)>,
    ) -> T {
        let mut block = |store: &mut Self, why: String| {
            store.blocked.insert(file);
            problems.push((file.to_owned(), why));
        };
        let text = match std::fs::read_to_string(self.dir.join(file)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
            Err(e) => {
                block(self, format!("could not be read ({:?})", e.kind()));
                return T::default();
            }
        };
        let Ok(Versioned { schema_version }) = serde_json::from_str::<Versioned>(&text) else {
            block(self, "is not valid, so it was not used".to_owned());
            return T::default();
        };
        if !(OLDEST_READABLE..=SCHEMA_VERSION).contains(&schema_version) {
            block(
                self,
                format!(
                    "schema version {schema_version} is not one this version reads ({SCHEMA_VERSION})"
                ),
            );
            return T::default();
        }
        if let Ok(parsed) = serde_json::from_str::<In<T>>(&text) {
            parsed.items
        } else {
            block(self, "is not valid, so it was not used".to_owned());
            T::default()
        }
    }

    fn write<T: Serialize>(&self, file: &'static str, items: &T) -> Result<(), StoreError> {
        if self.blocked.contains(file) {
            return Err(StoreError::Blocked {
                file: file.to_owned(),
            });
        }
        let fail = |kind: String| StoreError::Write {
            file: file.to_owned(),
            kind,
        };
        let text = serde_json::to_string(&Out {
            schema_version: SCHEMA_VERSION,
            items,
        })
        .map_err(|_| fail("serialize".to_owned()))?;
        write_atomic(&self.dir.join(file), &text).map_err(|e| fail(format!("{:?}", e.kind())))
    }

    /// Replaces `sre-issues.json` with the book.
    ///
    /// # Errors
    ///
    /// [`StoreError::Blocked`] when the file was unreadable at open (it is left alone), or
    /// [`StoreError::Write`].
    pub fn save_book(&self, book: &IssueBook) -> Result<(), StoreError> {
        self.write(
            ISSUES,
            &IssueFile {
                issues: book.issues().into_iter().cloned().collect(),
                mutes: book.mutes().to_vec(),
            },
        )
    }

    /// Replaces `sre-agent.json`.
    ///
    /// # Errors
    ///
    /// As [`SreStore::save_book`].
    pub fn save_agent(&self, state: &AgentState) -> Result<(), StoreError> {
        self.write(AGENT, state)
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
        let _cleanup = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::sre::{DetectorKind, MuteScope};

    fn ctx(n: &str) -> ContextId {
        ContextId(n.to_owned())
    }

    /// derived (owner decision 2026-12-09, "Yes, resume automatically", design Owner questions):
    /// on with contexts resumes them (sorted, deduplicated), triage only if it was on; off resumes
    /// nothing even with contexts and triage set; on with no contexts watches nothing and so does
    /// not triage.
    #[test]
    fn resume_follows_what_the_agent_was_doing() {
        let on = AgentState {
            running: true,
            watched: vec![ctx("kind-dev"), ctx("staging-eu"), ctx("kind-dev")],
            triage: true,
            paused_at: None,
        };
        assert_eq!(
            resume_plan(&on),
            Resume {
                watch: vec![ctx("kind-dev"), ctx("staging-eu")],
                triage: true
            }
        );
        let no_triage = AgentState {
            triage: false,
            ..on.clone()
        };
        assert!(!resume_plan(&no_triage).triage);
        let off = AgentState {
            running: false,
            ..on
        };
        assert_eq!(resume_plan(&off), Resume::default());
        let empty = AgentState {
            running: true,
            watched: vec![],
            triage: true,
            paused_at: None,
        };
        assert_eq!(resume_plan(&empty), Resume::default());
        assert_eq!(resume_plan(&AgentState::default()), Resume::default());
    }

    /// derived (design: storage format "JSON files like the twin's, `schema_version`"): what is
    /// saved is read back, mute rules and agent state included.
    #[test]
    fn saved_state_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let (store, loaded) = SreStore::open(dir.path()).unwrap();
        assert_eq!(loaded.problems.len(), 0);
        let mut book = IssueBook::default();
        book.mute(
            ctx("c"),
            DetectorKind::CrashLoop,
            MuteScope::Namespace("payments".to_owned()),
        );
        let state = AgentState {
            running: true,
            watched: vec![ctx("c")],
            triage: false,
            paused_at: None,
        };
        store.save_book(&book).unwrap();
        store.save_agent(&state).unwrap();
        let (_again, loaded) = SreStore::open(dir.path()).unwrap();
        assert_eq!(loaded.agent, state);
        assert_eq!(loaded.book.mutes(), book.mutes());
    }

    /// derived (Wave 33 plan): a version 1 file (no triage or explain fields) is read, and the
    /// next write is version 2; version 3 is a newer build's file and is refused.
    #[test]
    fn a_version_one_file_reads_and_the_next_write_is_version_two() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(ISSUES),
            r#"{"schema_version":1,"items":{"issues":[],"mutes":[]}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join(AGENT),
            r#"{"schema_version":3,"items":{"running":true}}"#,
        )
        .unwrap();
        let (store, loaded) = SreStore::open(dir.path()).unwrap();
        assert_eq!(loaded.problems.len(), 1, "{:?}", loaded.problems);
        assert_eq!(loaded.problems[0].0, AGENT);
        store.save_book(&IssueBook::default()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(ISSUES)).unwrap();
        assert!(text.contains("\"schema_version\":2"), "{text}");
    }

    /// derived: a triage verdict and kept answers are there again after a restart.
    #[test]
    fn triage_and_answers_survive_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = SreStore::open(dir.path()).unwrap();
        let mut issue = crate::sre::triage::tests_brief::issue();
        issue.triage = None;
        issue.explain.clear();
        let id = issue.id.clone();
        let mut book = IssueBook::from_parts(vec![issue], vec![]);
        let basis = book.get(&id).unwrap().basis();
        let at = std::time::UNIX_EPOCH;
        book.set_triage(
            &id,
            kubecortex_core::sre::Triage {
                result: kubecortex_core::sre::TriageResult::Verdict {
                    verdict: kubecortex_core::sre::TriageVerdict::CanWait,
                    reason: "r".to_owned(),
                },
                by: "Codex".to_owned(),
                at,
                basis,
            },
        )
        .unwrap();
        book.add_explain(
            &id,
            kubecortex_core::sre::ExplainAnswer {
                question: "q".to_owned(),
                text: "a".to_owned(),
                by: "Codex".to_owned(),
                at,
            },
        )
        .unwrap();
        store.save_book(&book).unwrap();
        let (_s, loaded) = SreStore::open(dir.path()).unwrap();
        // derived (Wave 35, `SentMark::push`): a push outcome describes this run's connections
        // and is never saved, so it comes back as `None`; everything else survives as written.
        let mut expected = book.get(&id).cloned();
        if let Some(sent) = expected.as_mut().and_then(|i| i.sent.as_mut()) {
            assert!(sent.push.is_some(), "the fixture carries a push outcome");
            sent.push = None;
        }
        assert_eq!(loaded.book.get(&id).cloned(), expected);
    }

    /// derived (rule A1): an unreadable file is reported and survives every later write; a newer
    /// schema is reported and never downgraded.
    #[test]
    fn an_unreadable_or_newer_file_is_kept_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(ISSUES), "{not json").unwrap();
        std::fs::write(
            dir.path().join(AGENT),
            r#"{"schema_version":99,"items":{"running":true}}"#,
        )
        .unwrap();
        let (store, loaded) = SreStore::open(dir.path()).unwrap();
        assert_eq!(loaded.problems.len(), 2);
        assert!(!loaded.agent.running);
        assert!(matches!(
            store.save_book(&IssueBook::default()),
            Err(StoreError::Blocked { .. })
        ));
        assert!(matches!(
            store.save_agent(&AgentState::default()),
            Err(StoreError::Blocked { .. })
        ));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(ISSUES)).unwrap(),
            "{not json"
        );
        assert!(
            std::fs::read_to_string(dir.path().join(AGENT))
                .unwrap()
                .contains("99")
        );
    }

    /// derived (D7, ported twin test): the files are 0600 and no temp file is left.
    #[cfg(unix)]
    #[test]
    fn files_are_private_and_no_temp_file_remains() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (store, _loaded) = SreStore::open(dir.path()).unwrap();
        store.save_book(&IssueBook::default()).unwrap();
        store.save_agent(&AgentState::default()).unwrap();
        for f in [ISSUES, AGENT] {
            let mode = std::fs::metadata(dir.path().join(f))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{f}");
        }
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|n| std::path::Path::new(n)
                .extension()
                .is_none_or(|e| e != "tmp")),
            "{names:?}"
        );
    }
}
