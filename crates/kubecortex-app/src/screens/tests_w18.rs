//! Wave 18: the first read of a list is a skeleton, and a read again keeps its rows
//! (`docs/plans/wave-18.md`).
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)", rules 1 to 3 and owner decisions 7 and 8 (docs/plans/wave-18.md), and rule A1
//! (nothing is shown until read). The injected `TestClock` stands in for time.

use super::tests::{H, WIDE, lab, pod, rows};
use crate::app::tests::{TestClock, harness_sized, has_label, wait_until};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, Gate, Step};
use kubecortex_core::QueryErrorKind;
use std::sync::Arc;

/// Opens the first context's Pods screen and returns the clock the test moves.
fn open_pods_clocked(backend: FixtureBackend) -> (H, Arc<TestClock>) {
    let (mut h, clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry in the sidebar or tab bar")
        .click();
    h.run_steps(2);
    (h, clock)
}

#[test]
fn a_lists_first_read_is_a_skeleton_with_real_headers_and_no_row_text() {
    let (h, _clock) = open_pods_clocked(lab(vec![Step::Hang]));
    // The region is named from the first frame, whatever the label is doing.
    h.get_by_label("Loading pods from lab");
    // The list's real headers stay: they are the screen's own words.
    for header in ["Name", "Status", "Ready", "Restarts", "Age"] {
        h.get_by_label(header);
    }
    // The old card is gone, and nothing says "no pods" or "0".
    assert!(h.query_by_label_contains("Connecting to lab").is_none());
    assert!(h.query_by_label_contains("No pods in").is_none());
    assert!(h.query_by_label_contains("not here yet").is_none());
}

#[test]
fn the_label_is_hidden_under_two_seconds_shown_at_two_and_amber_from_fifteen() {
    let (mut h, clock) = open_pods_clocked(lab(vec![Step::Hang]));
    // 0 s: the line is reserved, with no words.
    assert!(h.query_by_label_contains("Reading pods from lab").is_none());
    clock.advance(1);
    h.run_steps(2);
    assert!(h.query_by_label_contains("Reading pods from lab").is_none());
    clock.advance(1);
    h.run_steps(2);
    h.get_by_label("Reading pods from lab\u{2026} 2 s");
    clock.advance(13);
    h.run_steps(2);
    h.get_by_label("Reading pods from lab\u{2026} 15 s. No answer from the API server yet");
}

#[test]
fn a_timeout_is_the_existing_failure_card_not_a_skeleton() {
    let failed = Step::Failed(
        QueryErrorKind::ConnectionFailed,
        "TLS handshake timeout".to_owned(),
    );
    let (h, _clock) = open_pods_clocked(lab(vec![failed]));
    h.get_by_label("Cannot reach lab");
    // Wave 19, decision 5: a first read that never answered says so (was: "No pods are shown,
    // because none of them would be current.").
    h.get_by_label_contains("Pods are hidden because the API server has not answered yet.");
    assert!(h.query_by_label("Loading pods from lab").is_none());
}

// derived: Wave 19 U14 (design/mock/NOTES.md): the failure card holds Reconnect, Connection details
// and Copy error, and the cause stays on it.
#[test]
fn the_failure_card_holds_reconnect_connection_details_and_copy_error() {
    let failed = Step::Failed(
        QueryErrorKind::ConnectionFailed,
        "TLS handshake timeout".to_owned(),
    );
    let (mut h, _clock) = open_pods_clocked(lab(vec![failed]));
    h.get_by_label("Reconnect");
    h.get_by_label("Copy error");
    assert!(
        h.query_all_by_label_contains("TLS handshake timeout")
            .count()
            >= 1
    );
    h.get_by_label("Connection details").click();
    h.run_steps(3);
    h.get_by_label_contains("Request:");
}

#[test]
fn a_read_again_keeps_the_rows_and_says_when_they_were_read() {
    let gate = Gate::new();
    let script = vec![
        Step::Until(gate.clone()),
        rows(vec![pod("web", "web-1", "Running", 0)]),
    ];
    let (mut h, clock) = open_pods_clocked(lab(script));
    gate.open();
    wait_until(&mut h, "the rows", |h| {
        h.query_all_by_label_contains("web-1").next().is_some()
    });
    clock.advance(30);
    h.run_steps(2);
    // The next watch waits on the gate again: the answer is "not there yet".
    gate.close();
    h.key_press(egui::Key::F5);
    h.run_steps(3);
    // Rows stay; nothing is cleared for a refresh (rule 1), and no skeleton is drawn.
    assert!(h.query_all_by_label_contains("web-1").next().is_some());
    assert!(h.query_by_label("Loading pods from lab").is_none());
    // fixture_epoch + 30 s is the time the rows were last known to be current (the refresh
    // started then). The marker says so on the freshness edge (owner decision 8).
    h.get_by_label_contains("Reading again \u{b7} 1 pod as read at ");
    gate.open();
    wait_until(&mut h, "the new answer", |h| {
        h.query_by_label_contains("Reading again").is_none()
    });
    assert!(h.query_by_label_contains("Reading again").is_none());
}

#[test]
fn the_sidebar_count_is_a_shimmer_pill_while_it_is_unread_never_a_zero() {
    // provenance: derived from design rule 3 (docs/plans/wave-18.md, "Sidebar counts show a
    // shimmer pill, never 0") and rule A1. The pill is drawn, so the entry's accessible name says
    // the count is not read; no "0" and no number is claimed.
    let (h, _clock) = open_pods_clocked(lab(vec![Step::Hang]));
    h.get_by_label("Problems, count not read yet");
    assert!(h.query_by_label("Problems").is_none());
    assert!(h.query_by_label_contains("Problems, 0").is_none());
}
