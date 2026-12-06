//! The twin's files through `Api` (Wave 8 step 0, second half): a corrupt or newer file is a
//! `TwinIssue` and is never overwritten, files are 0600, and Forget leaves no byte of the
//! forgotten text in any file of the store.
//!
//! Expected values are `derived` from `docs/plans/wave-8.md` ("Memory", "Forget", Tests:
//! "after Forget, no byte of the old text is in any file"; "a corrupt file is a `TwinIssue`, not
//! overwritten") and the masking rules in `assistant/mask.rs`, never read back from the engine.
#![cfg(feature = "fixtures")]
#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]

use super::Api;
use super::test_support_free::{FixedClock, api_over};
use crate::FixtureBackend;
use crate::twin::TwinSeed;
use crate::twin::tests::TempDir;
use kubecortex_core::{Clock, ContextId, MemoryKey, TwinError};
use std::path::Path;
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

/// A seeded twin keeping its files in `dir`.
fn open(dir: &Path) -> Api {
    api_over(Arc::new(FixtureBackend::demo()))
        .with_twin_seed(TwinSeed::staging_eu(FixedClock.now()))
        .with_twin_store(dir)
        .unwrap()
}

/// Every byte of every file in `dir`, with the file names, lossily as text.
fn everything(dir: &Path) -> String {
    let mut out = String::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push_str(&path.file_name().unwrap().to_string_lossy());
        out.push('\n');
        out.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        out.push('\n');
    }
    out
}

/// derived: wave-8.md ("unreadable file is a `TwinIssue` shown on Twin home and the file is not
/// overwritten"). A corrupt `incidents.json` is shown as one issue on Twin home; a later change
/// that persists (adding a fact) leaves its bytes alone, still shows exactly one issue for it,
/// and the other files are written.
#[test]
fn a_corrupt_file_shows_on_twin_home_and_survives_every_later_write() {
    let tmp = TempDir::new("api-corrupt");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let garbage = "{\"schema_version\":1,\"items\":[ nope";
    std::fs::write(tmp.path().join("incidents.json"), garbage).unwrap();
    let api = open(tmp.path());
    let issues = api.twin_status().issues;
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].file, "incidents.json");
    for n in 0..3 {
        api.twin_add_fact(&staging(), &format!("fact number {n} about ledger-db"))
            .unwrap();
    }
    let issues = api.twin_status().issues;
    assert_eq!(
        issues.len(),
        1,
        "one issue per file, not one per write: {issues:?}"
    );
    assert_eq!(issues[0].file, "incidents.json");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("incidents.json")).unwrap(),
        garbage
    );
    assert!(
        std::fs::read_to_string(tmp.path().join("memory.json"))
            .unwrap()
            .contains("fact number 2")
    );
}

/// derived: store.rs, "a file from a newer schema is refused the same way": a `memory.json`
/// written by a later version (schema 2) is an issue, the twin starts with its seed memory, and
/// adding a fact does not replace the newer file.
#[test]
fn a_newer_schema_is_shown_and_never_downgraded() {
    let tmp = TempDir::new("api-newer");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let newer = "{\"schema_version\":2,\"items\":{\"future\":true}}";
    std::fs::write(tmp.path().join("memory.json"), newer).unwrap();
    let api = open(tmp.path());
    let issues = api.twin_status().issues;
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].file, "memory.json");
    assert!(issues[0].reason.contains('2'), "{}", issues[0].reason);
    let _ = api.twin_add_fact(&staging(), "a fact typed after the newer file was found");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("memory.json")).unwrap(),
        newer
    );
}

/// derived: wave-8.md "stored 0600": after changes that write memory, activity, incidents and
/// findings through the Api, every file in the twin directory is owner-only, and no temporary
/// file remains.
#[cfg(unix)]
#[test]
fn every_file_the_api_writes_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("api-mode");
    let api = open(tmp.path());
    api.twin_add_fact(&staging(), "a plain fact").unwrap();
    api.twin_start().unwrap();
    api.twin_pause().unwrap();
    let mut seen = 0;
    for entry in std::fs::read_dir(tmp.path()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(
            std::path::Path::new(&name)
                .extension()
                .is_none_or(|e| e != "tmp"),
            "{name}"
        );
        let mode = entry.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
        seen += 1;
    }
    assert!(
        seen >= 4,
        "memory, incidents, findings and activity are written"
    );
}

/// The fact and runbook tombstones exist and hold only the key.
fn assert_tombstones(
    memory: &kubecortex_core::MemorySnapshot,
    fact: impl std::fmt::Display,
    book: impl std::fmt::Display,
    key: &str,
) {
    for want in [format!("fact:{fact}"), format!("runbook:{book}")] {
        assert!(memory.tombstones.iter().any(|t| t.key == want), "{want}");
    }
    assert!(
        memory.tombstones.iter().all(|t| !t.key.contains("canary")),
        "a tombstone holds the key only: {:?} ({key})",
        memory.tombstones
    );
}

/// derived: wave-8.md, "Forget": "no byte of the old text is in any file". A fact, a runbook and
/// an edited baseline are added with a canary in their text, the files hold it, each is forgotten,
/// and then no file in the directory holds any part of the canary (not even in the activity log or
/// a leftover temporary file); the tombstone holds only the key. Opening the files again does not
/// bring the text back.
#[test]
fn forget_leaves_no_byte_of_the_forgotten_text_in_any_file() {
    let tmp = TempDir::new("api-forget");
    let api = open(tmp.path());
    let fact = api
        .twin_add_fact(
            &staging(),
            "zq-canary-fact-8841 the ledger sidecar restarts nightly",
        )
        .unwrap();
    let book = api
        .twin_import_runbook(
            &staging(),
            "zq-canary-title-8842 sidecar runbook",
            "wiki.example.com/zq-canary-source-8843",
            "step one zq-canary-body-8844\nstep two: check the sidecar",
        )
        .unwrap();
    let after_add = everything(tmp.path());
    for canary in [
        "zq-canary-fact-8841",
        "zq-canary-body-8844",
        "zq-canary-title-8842",
    ] {
        assert!(
            after_add.contains(canary),
            "the store holds {canary} before Forget"
        );
    }
    api.twin_forget(&MemoryKey::Fact(fact.id)).unwrap();
    api.twin_forget(&MemoryKey::Runbook(book.id)).unwrap();
    let key = kubecortex_core::BaselineMeasure::RestartsPerDay.code();
    let baseline = api.twin_memory().baselines[0].clone();
    let baseline_key = baseline.key();
    api.twin_edit_baseline(&baseline_key, 0, 9).unwrap();
    api.twin_forget(&baseline_key).unwrap();
    let after = everything(tmp.path());
    for gone in [
        "zq-canary",
        "8841",
        "8842",
        "8843",
        "8844",
        "ledger sidecar",
        "sidecar runbook",
        "step one",
    ] {
        assert!(!after.contains(gone), "{gone} is still in the store");
    }
    let memory = api.twin_memory();
    assert!(memory.facts.iter().all(|f| f.id != fact.id));
    assert!(memory.runbooks.iter().all(|r| r.id != book.id));
    assert_tombstones(&memory, fact.id, book.id, key);
    // A fresh engine over the same directory does not bring the text back.
    drop(api);
    let again = open(tmp.path());
    let memory = again.twin_memory();
    assert!(memory.facts.iter().all(|f| !f.text.contains("zq-canary")));
    assert!(
        memory
            .runbooks
            .iter()
            .all(|r| !r.text.contains("zq-canary"))
    );
    assert_tombstones(&memory, fact.id, book.id, key);
    assert!(!everything(tmp.path()).contains("zq-canary"));
}

/// derived: wave-8.md, Tests, Memory: "canaries typed as a fact or imported in a runbook are
/// refused and absent from every file and log". Three credential shapes the masking list
/// catches (`password=<value>`, a Bearer token, a URL with a password) are refused as a fact,
/// and as a runbook body and title; nothing of them reaches a file or the activity log.
#[test]
fn a_credential_is_refused_and_absent_from_every_file_and_the_log() {
    let tmp = TempDir::new("api-canary");
    let api = open(tmp.path());
    let facts_before = api.twin_memory().facts.len();
    let books_before = api.twin_memory().runbooks.len();
    let canaries = [
        "the db password=zq-secret-7731-canary was rotated",
        "call it with Authorization: Bearer zq7732canary.zq7732canary.zq7732canary",
        "dsn postgres://app:zq-secret-7733-canary@db.example.com:5432/ledger",
    ];
    for text in canaries {
        let fact = api.twin_add_fact(&staging(), text);
        assert!(
            matches!(fact, Err(TwinError::Refused { .. })),
            "{text}: {fact:?}"
        );
        let body = api.twin_import_runbook(&staging(), "plain title", "source", text);
        assert!(
            matches!(body, Err(TwinError::Refused { .. })),
            "{text}: {body:?}"
        );
        let title = api.twin_import_runbook(&staging(), text, "source", "plain body");
        assert!(
            matches!(title, Err(TwinError::Refused { .. })),
            "{text}: {title:?}"
        );
    }
    assert_eq!(api.twin_memory().facts.len(), facts_before);
    assert_eq!(api.twin_memory().runbooks.len(), books_before);
    api.twin_add_fact(&staging(), "a harmless fact so the files are written")
        .unwrap();
    let files = everything(tmp.path());
    let log: String = api
        .twin_activity(&kubecortex_core::ActivityFilter::default())
        .into_iter()
        .map(|e| e.text)
        .collect();
    for needle in ["zq-secret-7731", "zq7732canary", "zq-secret-7733"] {
        assert!(!files.contains(needle), "{needle} reached a file");
        assert!(!log.contains(needle), "{needle} reached the log");
    }
}
