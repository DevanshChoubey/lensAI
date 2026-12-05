//! Wave 18: the Metrics tabs' charts while a read again of the same range has not answered
//! (`docs/plans/wave-18.md`; `design/mock/NOTES.md` Wave 18 decisions 10 and 11, shots 23 to 26),
//! on the node, workload, claim and pod tabs over `FixtureBackend`.
//!
//! provenance: derived from the approved design, decisions 10 and 11:
//! - the drawn charts stay, and one marker sits under the History header: "Reading again
//!   · history as read at hh:mm:ss · N s", then "Charts stay as last read until the new answer
//!   arrives."; hh:mm:ss is when the shown data was read and N counts from the re-read request,
//!   both by the injected clock (rule C6), which stands at the fixture epoch 08:00:00 UTC; the
//!   data was read at 08:00:00 and Read again is pressed 40 s later;
//! - from 15 s (`SLOW_CONNECT`) the marker is amber and adds ". No answer from the API server
//!   yet"; its region is named "Reading history again"; the cached notice is hidden meanwhile;
//! - a re-read that is lost keeps the charts under a bad notice "History was not read again"
//!   with "The request stopped before Prometheus answered. The charts below are as read at
//!   hh:mm:ss, not now." and a Read again button;
//! - a ticking label repaints about once a second, never at the skeleton's 33 ms.

use super::tests::{H, app_over, count, open_metrics, pick, switched_with_loss, used, wait_for};
use crate::app::tests::TestClock;
use crate::skeleton;
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const MARKER: &str = "Reading again \u{b7} history as read at 08:00:00 \u{b7} ";
const KEPT: &str = "Charts stay as last read until the new answer arrives.";
const CACHED: &str = "cached (kept for one step, 90 s) \u{b7} step 90 s, 241 points";
const LOST_TITLE: &str = "History was not read again";
const LOST_BODY: &str = "The request stopped before Prometheus answered. The charts below are as read at 08:00:00, not now.";

/// Away and back within one step, so the answer is the cached one and offers Read again.
fn cached(screen: &str, row: &str) -> (H, Arc<TestClock>, Arc<AtomicBool>, Arc<AtomicBool>) {
    let (backend, hold, lose) = switched_with_loss(&PromScenario::demo());
    let (mut h, clock) = app_over(backend, used());
    open_metrics(&mut h, screen, row);
    pick(&mut h, "6 h");
    wait_for(&mut h, "step 90 s, 241 points");
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, "step 15 s, 241 points");
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    (h, clock, hold, lose)
}

/// Screen, row, and how many times the cached source line is read. Wave 19 (U13): the line most
/// charts share is said once under History and a chart from another source keeps its own, so
/// Nodes (three node-exporter charts + Pods), Deployments (cAdvisor + kube-state-metrics) and
/// Pods (four cAdvisor charts + restarts) read it twice; the one Volume claims chart reads it once.
const TABS: [(&str, &str, usize); 4] = [
    ("Nodes", "ip-10-4-2-57.example.internal", 2),
    ("Deployments", "checkout-api", 2),
    ("Volume claims", "data-fraud-score-0", 1),
    ("Pods", "payments-gateway-66b4d7c8f-lm5sd", 2),
];

#[test]
fn a_same_range_read_again_says_so_under_the_header_and_keeps_every_chart() {
    for (screen, row, charts) in TABS {
        let (mut h, _clock, hold, _lose) = cached(screen, row);
        hold.store(true, Ordering::SeqCst);
        h.get_by_label("Read again").click();
        h.run_steps(4);
        h.get_by_label(&format!("{MARKER}0 s"));
        h.get_by_label(KEPT);
        h.get_by_label("Reading history again");
        assert_eq!(count(&h, CACHED), charts, "{screen}: every chart stays");
        assert!(
            h.query_by_label_contains("Cached result").is_none(),
            "{screen}: the cached notice is hidden while reading"
        );
        assert!(
            h.query_by_label("Loading history from Prometheus")
                .is_none(),
            "{screen}: no skeleton"
        );
    }
}

#[test]
fn the_marker_counts_from_the_request_and_turns_slow_at_fifteen_seconds() {
    let (mut h, clock, hold, _lose) = cached("Nodes", TABS[0].1);
    hold.store(true, Ordering::SeqCst);
    h.get_by_label("Read again").click();
    h.run_steps(3);
    clock.advance(5);
    h.run_steps(3);
    h.get_by_label(&format!("{MARKER}5 s"));
    assert!(
        h.query_by_label_contains("No answer from the API server yet")
            .is_none()
    );
    clock.advance(10);
    h.run_steps(3);
    h.get_by_label(&format!("{MARKER}15 s. No answer from the API server yet"));
    // The answer lands: the marker goes, the new series is drawn.
    hold.store(false, Ordering::SeqCst);
    wait_for(&mut h, "sampled 08:00 \u{b7} step 90 s, 241 points");
    assert!(h.query_by_label_contains("Reading again").is_none());
    assert!(h.query_by_label(KEPT).is_none());
}

#[test]
fn a_ticking_marker_repaints_about_once_a_second_not_at_the_skeleton_clock() {
    let (mut h, _clock, hold, _lose) = cached("Nodes", TABS[0].1);
    hold.store(true, Ordering::SeqCst);
    h.get_by_label("Read again").click();
    h.run_steps(4);
    assert_eq!(skeleton::requested_repaint(&h.ctx), None);
}

#[test]
fn a_range_change_during_a_read_again_shows_the_skeleton() {
    let (mut h, _clock, hold, _lose) = cached("Nodes", TABS[0].1);
    hold.store(true, Ordering::SeqCst);
    h.get_by_label("Read again").click();
    h.run_steps(3);
    pick(&mut h, "24 h");
    wait_for(&mut h, "Loading history from Prometheus");
    assert!(h.query_by_label_contains("Reading again").is_none());
}

#[test]
fn a_lost_read_again_keeps_the_charts_under_a_bad_notice_and_can_be_read_again() {
    for (screen, row, charts) in TABS {
        let (mut h, _clock, hold, lose) = cached(screen, row);
        lose.store(true, Ordering::SeqCst);
        h.get_by_label("Read again").click();
        wait_for(&mut h, LOST_TITLE);
        h.get_by_label(LOST_BODY);
        assert_eq!(count(&h, CACHED), charts, "{screen}: the charts stay");
        assert!(
            h.query_by_label("History was not read").is_none(),
            "{screen}: not the first-read card"
        );
        assert!(h.query_by_label_contains("Reading again").is_none());
        // Read again from the notice asks again, and the charts still stand under the marker.
        lose.store(false, Ordering::SeqCst);
        hold.store(true, Ordering::SeqCst);
        h.get_by_label("Read again").click();
        wait_for(&mut h, "Reading history again");
        assert!(h.query_by_label(LOST_TITLE).is_none(), "{screen}");
        assert_eq!(count(&h, CACHED), charts, "{screen}: still the old charts");
    }
}
