// Fixture-backed tests of the saved history, the Timeline and Compare (Wave 40). Provenance:
// `derived` from `docs/plans/2026-12-12-wave-40-gaps.md` (Decisions 2 and 3) and the mock
// (`design/mock/NOTES.md`, "Timeline" and "Compare"), read 2026-12-12; each test says what it
// worked out by hand. Names, sizes and secret values are fictional (rule E7).
#![cfg(feature = "fixtures")]

use super::test_support::api_over_fixture;
use super::test_support_free::{api_over, wait_ticket};
use super::{Api, CompareAnswer, CompareError};
use crate::fixture_backend::{self, FixtureBackend, Scenario};
use crate::history_store::{Limits, StoreStatus};
use crate::timeline::{EventsIn, TimelineFilter, TimelineRange};
use kubecortex_core::compare::{CompareRefusal, KeyVerdict, RowState};
use kubecortex_core::{ContextId, ObjectRef, ReadScope, ResourceKind, SecretKey, SecretRow};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const SENTINEL: &str = "SENTINEL-hunter2-xyzzy";

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn of(kind: ResourceKind, ns: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: Some(ns.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn files_in(dir: &std::path::Path) -> Vec<Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| std::fs::read(e.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn the_yaml_lines_carry_paths_that_name_list_items_by_name() {
    // derived: a map key's path is its parent's plus the key; a list item with a `name` is
    // `[name]`, otherwise `[index]`; the first key of an item sits after "- " and the others two
    // columns in.
    let yaml = "metadata:\n  name: api\n  labels: {}\nspec:\n  containers:\n  - name: app\n    image: r/app:1\n    ports:\n    - 80\n";
    let got: Vec<(String, String)> = super::compare::yaml_lines(yaml)
        .unwrap()
        .into_iter()
        .map(|l| (l.path, l.text))
        .collect();
    let want = [
        ("metadata", "metadata:"),
        ("metadata.name", "  name: api"),
        ("metadata.labels", "  labels: {}"),
        ("spec", "spec:"),
        ("spec.containers", "  containers:"),
        ("spec.containers[app].name", "  - name: app"),
        ("spec.containers[app].image", "    image: r/app:1"),
        ("spec.containers[app].ports", "    ports:"),
        ("spec.containers[app].ports[0]", "    - 80"),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect();
    assert_eq!(got, want);
}

fn compare_scenario() -> Scenario {
    let cm = |name: &str, retry: &str, rv: &str| {
        (
            (
                ResourceKind::ConfigMap,
                Some("checkout".to_owned()),
                name.to_owned(),
            ),
            format!(
                "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: {name}\n  namespace: checkout\n  resourceVersion: \"{rv}\"\ndata:\n  RETRY_MAX: \"{retry}\"\n  TIMEOUT_MS: \"3000\"\n"
            ),
        )
    };
    Scenario {
        objects: BTreeMap::from([
            cm("gateway-config", "5", "100"),
            cm("checkout-flags", "3", "200"),
        ]),
        ..Scenario::default()
    }
}

fn compare_backend(scenario: Scenario) -> FixtureBackend {
    FixtureBackend::new(vec![(
        fixture_backend::context_info("staging-eu", "kubeconfig", true),
        scenario,
    )])
}

#[test]
fn two_config_maps_line_up_with_the_difference_visible_and_the_noise_hidden() {
    // derived: A and B differ in RETRY_MAX (5 vs 3) and in resourceVersion (100 vs 200, noisy);
    // name differs too (metadata.name). Visible without noise: metadata.name and RETRY_MAX = 2
    // differences; the noisy row is resourceVersion only.
    let (api, _spy) = api_over_fixture(compare_backend(compare_scenario()));
    let answer = wait_ticket(api.compare(
        &of(ResourceKind::ConfigMap, "checkout", "gateway-config"),
        &of(ResourceKind::ConfigMap, "checkout", "checkout-flags"),
    ))
    .unwrap();
    let CompareAnswer::Objects(c) = answer else {
        panic!("expected two objects");
    };
    assert_eq!(c.hidden(), 1);
    assert_eq!(c.differing(false), 2);
    assert_eq!(c.differing(true), 3);
    let retry = c
        .rows
        .iter()
        .find(|r| r.a.as_ref().is_some_and(|l| l.path == "data.RETRY_MAX"))
        .unwrap();
    assert_eq!(retry.state, RowState::Changed);
    // derived: the line keeps its two-space indent and key; the quote style of the value is the
    // YAML writer's, so only the value's digit is asserted.
    let (a, b) = (
        &retry.a.as_ref().unwrap().text,
        &retry.b.as_ref().unwrap().text,
    );
    assert!(a.starts_with("  RETRY_MAX: ") && a.contains('5'), "{a}");
    assert!(b.starts_with("  RETRY_MAX: ") && b.contains('3'), "{b}");
}

#[test]
fn objects_of_different_kinds_are_refused_before_anything_is_read() {
    let (api, spy) = api_over_fixture(compare_backend(compare_scenario()));
    let result = wait_ticket(api.compare(
        &of(ResourceKind::Deployment, "checkout", "checkout-api"),
        &of(ResourceKind::Service, "checkout", "checkout-api"),
    ));
    assert!(matches!(
        result,
        Err(CompareError::Refused(CompareRefusal::DifferentKinds { .. }))
    ));
    assert_eq!(spy.yaml_reads.load(Ordering::SeqCst), 0);
    // A Secret against a ConfigMap is a different kind as well.
    let result = wait_ticket(api.compare(
        &of(ResourceKind::Secret, "checkout", "orders-queue"),
        &of(ResourceKind::ConfigMap, "checkout", "checkout-flags"),
    ));
    assert!(matches!(result, Err(CompareError::Refused(_))));
    assert_eq!(spy.yaml_reads.load(Ordering::SeqCst), 0);
}

#[test]
fn two_secrets_compare_by_key_with_sizes_and_the_answer_holds_no_value() {
    // derived (Decision 3): keys are Added, Removed, Changed or Same by comparing the values where
    // they are read; the answer carries names, sizes and verdicts only. host has equal values,
    // user has equal sizes (8 bytes) but different values, password is only in A, vhost only in B.
    let row = |name: &str, keys: &[(&str, u64)]| SecretRow {
        name: name.to_owned(),
        namespace: "checkout".to_owned(),
        type_: "Opaque".to_owned(),
        keys: keys
            .iter()
            .map(|(n, b)| SecretKey {
                name: (*n).to_owned(),
                bytes: *b,
            })
            .collect(),
        created: None,
    };
    let mut scenario = Scenario::default();
    scenario.problems.secret_snapshots = vec![vec![
        row("a-db", &[("host", 8), ("user", 8), ("password", 8)]),
        row("b-db", &[("host", 8), ("user", 8), ("vhost", 8)]),
    ]];
    let value = |s: &str| s.as_bytes().to_vec();
    scenario.secret_values = BTreeMap::from([
        (
            ("checkout".to_owned(), "a-db".to_owned(), "host".to_owned()),
            value("same-host"),
        ),
        (
            ("checkout".to_owned(), "b-db".to_owned(), "host".to_owned()),
            value("same-host"),
        ),
        (
            ("checkout".to_owned(), "a-db".to_owned(), "user".to_owned()),
            value(SENTINEL),
        ),
        (
            ("checkout".to_owned(), "b-db".to_owned(), "user".to_owned()),
            value("OTHER-sentinel-vv"),
        ),
    ]);
    let (api, _spy) = api_over_fixture(compare_backend(scenario));
    let answer = wait_ticket(api.compare(
        &of(ResourceKind::Secret, "checkout", "a-db"),
        &of(ResourceKind::Secret, "checkout", "b-db"),
    ))
    .unwrap();
    let CompareAnswer::Secrets(c) = &answer else {
        panic!("expected secrets");
    };
    let got: Vec<(&str, KeyVerdict)> = c
        .keys
        .iter()
        .map(|k| (k.name.as_str(), k.verdict))
        .collect();
    assert_eq!(
        got,
        [
            ("host", KeyVerdict::Same),
            ("password", KeyVerdict::Removed),
            ("user", KeyVerdict::Changed),
            ("vhost", KeyVerdict::Added),
        ]
    );
    let shown = format!("{answer:?}");
    assert!(
        !shown.contains(SENTINEL) && !shown.contains("same-host"),
        "{shown}"
    );
}

fn recording_api(dir: &std::path::Path) -> Api {
    // Two scripted reads (the demo's): the first starts the recording, the second shows
    // checkout-api's observedGeneration 11 to 12 (status) and payments-gateway's image (spec),
    // and orders-queue's password 24 to 32 bytes with a new key vhost (the Secret rows).
    api_over(Arc::new(FixtureBackend::demo())).with_history_dir(dir)
}

fn record_twice(api: &Api) {
    for _ in 0..2 {
        wait_ticket(api.record_changes(&staging(), &ReadScope::All));
    }
}

#[test]
fn what_the_app_saw_is_saved_and_is_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let api = recording_api(dir.path());
    record_twice(&api);
    let filter = TimelineFilter {
        range: TimelineRange::Hours6,
        ..TimelineFilter::default()
    };
    let view = api.timeline(&staging(), EventsIn { rows: &[] }, &filter);
    let names: Vec<(String, String)> = view
        .rows
        .iter()
        .map(|r| (r.object_kind.clone(), r.object_name.clone()))
        .collect();
    // Hand count of the scripted second read (fixture_backend/problems.rs): checkout-api's
    // observedGeneration 11 to 12 is one status change; payments-gateway's image 6.4.2 to 7.0.0 is
    // a spec change and its observedGeneration 14 to 15 a status change (two rows, a row is one
    // object and one kind of change); orders-queue's Secret keys are one spec change: four.
    assert_eq!(view.rows.len(), 4, "{names:?}");
    // A new Api over the same folder (a restart) reads them back.
    let again = api_over(Arc::new(FixtureBackend::demo())).with_history_dir(dir.path());
    wait_ticket(again.open_history(&staging()));
    let view2 = again.timeline(&staging(), EventsIn { rows: &[] }, &filter);
    assert_eq!(view2.rows.len(), 4);
    assert_eq!(view2.store, Some(StoreStatus::Readable));
}

#[test]
fn the_history_tab_reads_the_saved_changes() {
    let dir = tempfile::tempdir().unwrap();
    let api = recording_api(dir.path());
    record_twice(&api);
    let history = api
        .history_of(&of(
            ResourceKind::Deployment,
            "payments",
            "payments-gateway",
        ))
        .unwrap();
    let spec: Vec<&str> = history
        .rows
        .iter()
        .filter(|r| r.kind == crate::changes_log::ChangeKind::Spec)
        .map(|r| r.what.as_str())
        .collect();
    assert_eq!(spec.len(), 1);
    assert!(spec[0].contains("image"), "{spec:?}");
}

#[test]
fn a_secret_change_keeps_key_names_and_sizes_and_no_value_reaches_the_file() {
    // derived (Decision 2, rule D7): the Secret orders-queue gains key vhost (8 bytes) and its
    // password goes from 24 to 32 bytes. A Secret row holds names and sizes only, so the saved
    // file and the rows cannot hold a value; the test looks for the sentinel and its base64 anyway.
    // The strong test of a value handed to the recorder is in `changes_log::tests`.
    let dir = tempfile::tempdir().unwrap();
    let api = recording_api(dir.path());
    record_twice(&api);
    let rows = api.timeline(
        &staging(),
        EventsIn { rows: &[] },
        &TimelineFilter {
            range: TimelineRange::Hours6,
            kind: Some("Secret".to_owned()),
            ..TimelineFilter::default()
        },
    );
    assert_eq!(rows.rows.len(), 1);
    let row = &rows.rows[0];
    let lines: Vec<(String, Option<String>, Option<String>)> = row
        .diff
        .iter()
        .map(|l| (l.path.clone(), l.before.clone(), l.after.clone()))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "data[password]".to_owned(),
                Some("24 bytes".to_owned()),
                Some("32 bytes".to_owned())
            ),
            ("data[vhost]".to_owned(), None, Some("8 bytes".to_owned())),
        ]
    );
    assert_eq!(
        row.summary,
        "key password changed size, key vhost added (values are not stored)"
    );
    for bytes in files_in(dir.path()) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(SENTINEL), "the file holds a value");
        assert!(
            !text.contains("U0VOVElORUwt"),
            "the file holds a base64 value"
        );
    }
    assert!(!format!("{rows:?}").contains(SENTINEL));
}

#[test]
fn a_history_file_that_cannot_be_read_is_left_alone_and_events_still_show() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(crate::history_store::file_name(&staging()));
    std::fs::write(&path, b"{\"schema_version\":0}\nnot a change\n").unwrap();
    let before = std::fs::read(&path).unwrap();
    let api = recording_api(dir.path());
    record_twice(&api);
    let view = api.timeline(
        &staging(),
        EventsIn { rows: &[] },
        &TimelineFilter {
            range: TimelineRange::Hours6,
            ..TimelineFilter::default()
        },
    );
    assert_eq!(view.store, Some(StoreStatus::OtherSchema { found: 0 }));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Clear history, the user's choice, starts a new store.
    wait_ticket(api.clear_history(&staging())).unwrap();
    assert_eq!(api.history_status(&staging()), Some(StoreStatus::Readable));
}

#[test]
fn the_retention_and_cap_come_from_the_limits_given() {
    let dir = tempfile::tempdir().unwrap();
    let api = api_over(Arc::new(FixtureBackend::demo()))
        .with_history_dir(dir.path())
        .with_history_limits(Limits {
            retention: std::time::Duration::from_hours(48),
            cap_bytes: 1_000_000,
        });
    record_twice(&api);
    let info = api.history_info(&staging()).unwrap();
    assert_eq!(info.retention_days, 2);
    assert_eq!(info.cap_bytes, 1_000_000);
    // derived: the same four changes as the restart test (two reads of the demo).
    assert_eq!(info.changes, 4);
}
