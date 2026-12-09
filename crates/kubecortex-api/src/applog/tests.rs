//! The App log's buffer. provenance: derived. Newest first and the 500-line bound are this
//! module's stated contract; the masked form is `reads::mask`'s (rule D7, its rule 3: the value
//! after `password=` is replaced by `[masked]`, written out below, taken from that module's own
//! documented behaviour, not from running a new masker).

use super::*;
use std::time::{Duration, UNIX_EPOCH};

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

#[test]
fn lines_come_back_newest_first_with_their_level_and_source() {
    let log = AppLog::new();
    log.record(at(1), LogLevel::Info, "kubecortex_api", "first");
    log.record(at(2), LogLevel::Warn, "kubecortex_kube", "second");
    let lines = log.newest_first();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].message, "second");
    assert_eq!(lines[0].level, LogLevel::Warn);
    assert_eq!(lines[0].source, "kubecortex_kube");
    assert_eq!(lines[1].message, "first");
    assert_eq!(lines[1].level.word(), "INFO");
}

#[test]
fn only_the_last_500_lines_are_kept() {
    let log = AppLog::new();
    for i in 0..(CAPACITY + 3) {
        log.record(at(1), LogLevel::Info, "x", &format!("line {i}"));
    }
    let lines = log.newest_first();
    assert_eq!(lines.len(), 500);
    assert_eq!(lines[0].message, "line 502");
    assert_eq!(lines[499].message, "line 3");
}

#[test]
fn a_credential_in_a_message_is_masked_before_it_is_kept() {
    let log = AppLog::new();
    log.record(
        at(1),
        LogLevel::Warn,
        "x",
        "login failed password=CANARY-PW-9001 for depot",
    );
    let line = &log.newest_first()[0];
    assert!(!line.message.contains("CANARY-PW-9001"), "{}", line.message);
    assert!(line.message.contains("[masked]"), "{}", line.message);
}

#[test]
fn a_very_long_message_is_cut_with_an_ellipsis() {
    let log = AppLog::new();
    log.record(at(1), LogLevel::Info, "x", &"a ".repeat(2000));
    let line = &log.newest_first()[0];
    assert!(
        line.message.chars().count() <= 601,
        "{}",
        line.message.len()
    );
    assert!(line.message.ends_with('\u{2026}'));
}
