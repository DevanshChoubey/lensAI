//! Provenance: `derived` from the owner decision of 2026-12-12 (no Git hosts pane, so a kept token
//! must not outlive it; the keychain is touched only for users whose settings show they connected,
//! because a locked keyring prompts) and rule D7 (a token never reaches a log). Never the OS
//! keychain (rule E4).

use super::{KeychainError, OldTokenCleanup, OldTokenItem, forget};
use crate::SettingsStore;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A keychain that gives `answer` to every delete and counts the calls.
struct Fake {
    answer: Result<bool, KeychainError>,
    calls: AtomicUsize,
}

impl Fake {
    fn new(answer: Result<bool, KeychainError>) -> Self {
        Self {
            answer,
            calls: AtomicUsize::new(0),
        }
    }
}

impl OldTokenItem for Fake {
    fn delete(&self) -> Result<bool, KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.answer.clone()
    }
}

const OTHER_KEYS: &str =
    "[updates]\ncheck = \"weekly\"\n\n[clusters]\nprotected = [\"prod-payments\"]\n";
const OLD_TABLE: &str =
    "\n[git_hosts.github]\nlogin = \"example-user\"\nconnected_at = 1765284100\n";

fn store(text: &str) -> (tempfile::TempDir, std::path::PathBuf, SettingsStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, text).unwrap();
    let store = SettingsStore::open(&path);
    (dir, path, store)
}

fn other_keys_survive(text: &str) {
    assert!(text.contains("check = \"weekly\""), "{text}");
    assert!(text.contains("prod-payments"), "{text}");
}

/// Every event's level and fields, as text, while `f` runs on this thread.
fn logged<T>(f: impl FnOnce() -> T) -> (T, Vec<(tracing::Level, String)>) {
    struct Capture(Arc<Mutex<Vec<(tracing::Level, String)>>>);
    struct Fields(String);
    impl tracing::field::Visit for Fields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            use std::fmt::Write as _;
            let _ = write!(self.0, "{}={value:?} ", field.name());
        }
    }
    impl tracing::Subscriber for Capture {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = Fields(String::new());
            event.record(&mut fields);
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), fields.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    let lines = Arc::new(Mutex::new(Vec::new()));
    let out = tracing::subscriber::with_default(Capture(Arc::clone(&lines)), f);
    let got = lines.lock().unwrap().clone();
    (out, got)
}

#[test]
fn no_old_table_never_touches_the_keychain() {
    let fake = Fake::new(Ok(true));
    let (_dir, path, store) = store(OTHER_KEYS);
    assert_eq!(forget(&store, &fake), OldTokenCleanup::NoTable);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    let fake = Fake::new(Ok(true));
    let memory = SettingsStore::in_memory(kubecortex_core::Settings::default());
    assert_eq!(forget(&memory, &fake), OldTokenCleanup::NoTable);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    other_keys_survive(&std::fs::read_to_string(&path).unwrap());
}

#[test]
fn a_deleted_token_drops_the_table_and_keeps_the_other_keys() {
    let fake = Fake::new(Ok(true));
    let (_dir, path, store) = store(&format!("{OTHER_KEYS}{OLD_TABLE}"));
    assert_eq!(forget(&store, &fake), OldTokenCleanup::Removed);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("git_hosts"), "{text}");
    other_keys_survive(&text);
    // The next start finds no table and leaves the keychain alone.
    assert_eq!(forget(&store, &fake), OldTokenCleanup::NoTable);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn no_such_item_drops_the_table_too() {
    let fake = Fake::new(Ok(false));
    let (_dir, path, store) = store(&format!("{OTHER_KEYS}{OLD_TABLE}"));
    assert_eq!(forget(&store, &fake), OldTokenCleanup::NoneKept);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("git_hosts"), "{text}");
    other_keys_survive(&text);
}

#[test]
fn a_failing_keychain_keeps_the_table_logs_one_warning_and_no_token() {
    let fake = Fake::new(Err(KeychainError::Unavailable {
        reason: "no secret service".to_owned(),
    }));
    let (_dir, path, store) = store(&format!("{OTHER_KEYS}{OLD_TABLE}"));
    let (got, lines) = logged(|| forget(&store, &fake));
    assert!(
        matches!(
            got,
            OldTokenCleanup::Failed(KeychainError::Unavailable { .. })
        ),
        "{got:?}"
    );
    let warnings: Vec<_> = lines
        .iter()
        .filter(|(level, _)| *level == tracing::Level::WARN)
        .collect();
    assert_eq!(warnings.len(), 1, "{lines:?}");
    assert!(warnings[0].1.contains("no secret service"), "{lines:?}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[git_hosts.github]"),
        "kept for the next start: {text}"
    );
    other_keys_survive(&text);
    let everything = format!("{got:?} {lines:?} {text}");
    assert!(!everything.contains("ghp_"), "{everything}");
    assert!(
        !everything.to_lowercase().contains("token="),
        "{everything}"
    );
}

#[test]
fn the_item_is_the_one_the_old_pane_wrote() {
    // derived: crates/kubecortex-api/src/web/git_host.rs as of 10b499d (2026-12-09), the only
    // service and account that pane ever used.
    assert_eq!(super::SERVICE, "kubecortex-ai-git-host");
    assert_eq!(super::ACCOUNT, "github");
}
