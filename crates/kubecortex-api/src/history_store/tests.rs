//! Provenance: `derived` from the Wave 40 decisions (`docs/plans/2026-12-12-wave-40-gaps.md`,
//! Decisions 2) and the mock's Saved history states (`design/mock/NOTES.md`, "Timeline"): the
//! store keeps 7 days or a size cap per context, the oldest dropped first; a file that cannot be
//! read is never rewritten or deleted by the app, only by the user's Clear history; the file
//! carries a schema version. The file format (a header line, then one JSON line per change) is
//! this module's own definition, so sizes below are worked out from it by hand. Names are
//! fictional.

use super::*;
use kubecortex_core::{ContextId, ResourceKind};

const DAY: Duration = Duration::from_hours(24);

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn row(at: SystemTime, name: &str) -> StoredChange {
    StoredChange {
        at_ms: millis(at),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Deployment,
        name: name.to_owned(),
        change: ChangeKind::Spec,
        what: "spec.replicas changed".to_owned(),
        diff: vec![DiffLine {
            path: "spec.replicas".to_owned(),
            before: Some("2".to_owned()),
            after: Some("3".to_owned()),
        }],
        by: Some("helm".to_owned()),
    }
}

fn stores(dir: &Path, limits: Limits) -> HistoryStores {
    HistoryStores::new(Some(dir.to_path_buf()), limits)
}

fn file_of(dir: &Path) -> PathBuf {
    dir.join(file_name(&ctx()))
}

#[test]
fn a_context_name_cannot_leave_the_folder_or_name_a_hidden_file() {
    // derived: every byte outside [A-Za-z0-9_-] becomes %XX, so "." (2E), "/" (2F) and ":" (3A)
    // never appear in the stem.
    assert_eq!(
        file_name(&ContextId("../x:y".to_owned())),
        "%2E%2E%2Fx%3Ay.jsonl"
    );
    assert_eq!(file_name(&ctx()), "staging-eu.jsonl");
}

#[test]
fn saved_changes_are_there_again_after_a_restart_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let first = stores(dir.path(), Limits::default());
    first
        .append(
            &ctx(),
            t0(),
            vec![
                row(t0() - Duration::from_secs(60), "a"),
                row(t0() - Duration::from_secs(30), "b"),
            ],
        )
        .unwrap();
    let second = stores(dir.path(), Limits::default());
    second.ensure_loaded(&ctx(), t0());
    let names: Vec<String> = second
        .rows(&ctx(), |_| true)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["b", "a"]);
    assert_eq!(second.status(&ctx()), Some(StoreStatus::Readable));
}

#[test]
fn a_change_older_than_seven_days_is_dropped_and_one_of_six_days_is_kept() {
    // derived: retention is 7 days (Decision 2): 8 days old goes, 6 days old stays.
    let dir = tempfile::tempdir().unwrap();
    let s = stores(dir.path(), Limits::default());
    s.append(
        &ctx(),
        t0(),
        vec![row(t0() - 8 * DAY, "old"), row(t0() - 6 * DAY, "recent")],
    )
    .unwrap();
    let names: Vec<String> = s
        .rows(&ctx(), |_| true)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["recent"]);
    // The file agrees with memory.
    let again = stores(dir.path(), Limits::default());
    again.ensure_loaded(&ctx(), t0());
    assert_eq!(again.rows(&ctx(), |_| true).len(), 1);
}

#[test]
fn over_the_cap_the_oldest_changes_go_first() {
    // derived: the file is the header line plus one line per change, so a cap of the header plus
    // two rows of equal length holds exactly two of three equal rows, and they are the newest two.
    let probe = row(t0(), "r1");
    let row_len = u64::try_from(serde_json::to_string(&probe).unwrap().len() + 1).unwrap();
    let header_len = u64::try_from(header_line().len() + 1).unwrap();
    let limits = Limits {
        retention: RETENTION,
        cap_bytes: header_len + 2 * row_len,
    };
    let dir = tempfile::tempdir().unwrap();
    let s = stores(dir.path(), limits);
    let at = |n: u64| t0() - Duration::from_secs(100 - n);
    s.append(
        &ctx(),
        t0(),
        vec![row(at(1), "r1"), row(at(2), "r2"), row(at(3), "r3")],
    )
    .unwrap();
    let names: Vec<String> = s
        .rows(&ctx(), |_| true)
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["r3", "r2"]);
    let info = s.info(&ctx()).unwrap();
    assert!(info.used_bytes <= limits.cap_bytes);
    assert_eq!(
        std::fs::metadata(file_of(dir.path())).unwrap().len(),
        info.used_bytes
    );
}

#[test]
fn a_file_that_cannot_be_read_is_never_appended_to_pruned_or_rewritten() {
    // derived: Decision 2: "the app never rewrites or deletes a file it cannot read". A damaged
    // line, another schema (older and newer) and a file with no header are each left byte for byte.
    let header_other = |v: u32| format!("{{\"schema_version\":{v}}}\n");
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("damaged", {
            let mut b = header_line().into_bytes();
            b.extend_from_slice(b"\n{not json at all\n");
            b
        }),
        ("older", header_other(0).into_bytes()),
        ("newer", header_other(99).into_bytes()),
        ("no header", b"hello\n".to_vec()),
        ("not utf-8", vec![0xff, 0xfe, 0x00]),
    ];
    for (what, bytes) in cases {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file_of(dir.path()), &bytes).unwrap();
        let s = stores(dir.path(), Limits::default());
        s.ensure_loaded(&ctx(), t0());
        s.append(&ctx(), t0(), vec![row(t0(), "x")]).unwrap();
        assert!(
            !s.status(&ctx()).unwrap().writable(),
            "{what}: status {:?}",
            s.status(&ctx())
        );
        assert_eq!(s.rows(&ctx(), |_| true), Vec::new(), "{what}");
        assert_eq!(std::fs::read(file_of(dir.path())).unwrap(), bytes, "{what}");
    }
}

#[test]
fn a_schema_other_than_ours_says_which_it_found() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file_of(dir.path()), "{\"schema_version\":0}\n").unwrap();
    let s = stores(dir.path(), Limits::default());
    s.ensure_loaded(&ctx(), t0());
    assert_eq!(
        s.status(&ctx()),
        Some(StoreStatus::OtherSchema { found: 0 })
    );
}

#[test]
fn clear_replaces_a_file_that_could_not_be_read_with_an_empty_store() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file_of(dir.path()), b"garbage").unwrap();
    let s = stores(dir.path(), Limits::default());
    s.ensure_loaded(&ctx(), t0());
    assert!(!s.status(&ctx()).unwrap().writable());
    s.clear(&ctx()).unwrap();
    assert_eq!(s.status(&ctx()), Some(StoreStatus::Readable));
    s.append(&ctx(), t0(), vec![row(t0(), "after")]).unwrap();
    let fresh = stores(dir.path(), Limits::default());
    fresh.ensure_loaded(&ctx(), t0());
    assert_eq!(fresh.rows(&ctx(), |_| true).len(), 1);
}

#[test]
fn without_a_folder_changes_are_kept_for_the_session_and_say_so() {
    let s = HistoryStores::new(None, Limits::default());
    s.append(&ctx(), t0(), vec![row(t0(), "mem")]).unwrap();
    assert_eq!(s.status(&ctx()), Some(StoreStatus::SessionOnly));
    assert_eq!(s.rows(&ctx(), |_| true).len(), 1);
    assert_eq!(s.info(&ctx()).unwrap().path, None);
}

#[cfg(unix)]
#[test]
fn the_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let s = stores(dir.path(), Limits::default());
    s.append(&ctx(), t0(), vec![row(t0(), "x")]).unwrap();
    let mode = std::fs::metadata(file_of(dir.path()))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_first_line_names_the_schema_version() {
    let dir = tempfile::tempdir().unwrap();
    let s = stores(dir.path(), Limits::default());
    s.append(&ctx(), t0(), vec![row(t0(), "x")]).unwrap();
    let text = std::fs::read_to_string(file_of(dir.path())).unwrap();
    assert_eq!(text.lines().next(), Some("{\"schema_version\":1}"));
}
