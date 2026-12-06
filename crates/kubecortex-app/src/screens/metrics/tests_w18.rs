//! Wave 18: the Metrics tabs' charts while the history has not been read (`docs/plans/wave-18.md`,
//! "Chart skeletons"; `design/mock/NOTES.md` "Wave 18: loading", the chart rows, shots 10 and
//! 11), on the node, workload, claim and pod tabs over `FixtureBackend`.
//!
//! provenance: derived from the approved design and rule A1 (nothing is drawn until it is read):
//! - the region is named "Loading history from Prometheus" from the first frame; its label is
//!   "Reading history from Prometheus… N s", hidden under 2 s, shown from 2 s, and from 15 s
//!   (`SLOW_CONNECT`) it adds "No answer from the API server yet" (the mock's `skCap`);
//! - N counts from when the range query was sent, by the injected clock (rule C6): the test
//!   clock stands at the fixture epoch, and every time below is whole seconds after it;
//! - a range change is a new question, so it shows the skeleton; a read again of the same range
//!   keeps what was drawn (owner decision 5's rule for refreshes, `design/mock/NOTES.md` rule 1
//!   and decision 5);
//! - a skeleton asks for a repaint every 33 ms (100 ms in the reduced pulse) and nothing else
//!   does (`docs/plans/wave-18.md`, "Rules from the design").

use super::tests::{
    H, app_over, count, holding_ranges, open_metrics, pick, switched, used, wait_for,
};
use crate::app::tests::TestClock;
use crate::skeleton::{self, Motion};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;
use kubecortex_core::{ReduceMotion, Settings};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const REGION: &str = "Loading history from Prometheus";
const LABEL: &str = "Reading history from Prometheus\u{2026}";
const NODE: &str = "ip-10-4-2-57.example.internal";
const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
const CHECKOUT: &str = "checkout-api";
const BOUND: &str = "data-fraud-score-0";
const SAMPLED: &str = "sampled 08:00";

fn held(screen: &str, row: &str) -> (H, Arc<TestClock>) {
    let (mut h, clock) = app_over(holding_ranges(&PromScenario::demo()), used());
    open_metrics(&mut h, screen, row);
    wait_for(&mut h, REGION);
    (h, clock)
}

/// The tab asked and answered, then every later range query held.
fn answered_then_held(screen: &str, row: &str) -> (H, Arc<TestClock>, Arc<AtomicBool>) {
    let (backend, hold) = switched(&PromScenario::demo());
    let (mut h, clock) = app_over(backend, used());
    open_metrics(&mut h, screen, row);
    wait_for(&mut h, SAMPLED);
    (h, clock, hold)
}

fn no_data(h: &H) {
    assert!(h.query_by_label_contains("latest").is_none(), "no figure");
    assert!(
        h.query_by_label_contains(SAMPLED).is_none(),
        "no source line"
    );
    assert!(
        h.query_by_label_contains("Nothing is drawn until Prometheus answers")
            .is_none(),
        "the old line is the label now"
    );
}

#[test]
fn node_charts_loading_show_titles_units_and_the_region_and_no_data() {
    let (h, _clock) = held("Nodes", NODE);
    for (title, unit) in [
        ("CPU used", "millicores"),
        ("Memory available", "MiB"),
        ("Filesystem free", "GiB, per mountpoint"),
        ("Pods", "count"),
    ] {
        // The chart's own name carries its title ("Pods" is also the sidebar's entry).
        h.get_by_label(unit);
        h.get_by_label(&format!("{title}, 1 h, reading"));
    }
    assert_eq!(count(&h, "asking Prometheus \u{b7} step 15 s"), 4);
    no_data(&h);
}

#[test]
fn workload_charts_loading_show_titles_units_and_the_region_and_no_data() {
    let (h, _clock) = held("Deployments", CHECKOUT);
    for (title, unit) in [("CPU", "millicores"), ("Memory", "MiB, working set")] {
        h.get_all_by_label(title).next().expect("the title");
        h.get_by_label(unit);
    }
    h.get_by_label("CPU, 1 h, reading");
    assert_eq!(count(&h, "asking Prometheus \u{b7} step 15 s"), 3);
    no_data(&h);
}

#[test]
fn claim_chart_loading_shows_title_unit_and_the_region_and_no_data() {
    let (h, _clock) = held("Volume claims", BOUND);
    h.get_by_label("Volume");
    h.get_by_label("GiB, used and capacity");
    h.get_by_label("Volume, 1 h, reading");
    assert_eq!(count(&h, "asking Prometheus \u{b7} step 15 s"), 1);
    no_data(&h);
}

#[test]
fn pod_charts_loading_show_titles_units_and_the_region_and_no_data() {
    let (h, _clock) = held("Pods", GATEWAY);
    for (title, unit) in [
        ("CPU", "millicores"),
        ("Memory", "MiB, working set"),
        ("Restarts", "count"),
        ("Network", "KiB/s, rx and tx per interface"),
        ("Filesystem I/O", "KiB/s, read and write"),
    ] {
        h.get_all_by_label(title).next().expect("the title");
        h.get_by_label(unit);
        h.get_by_label(&format!("{title}, 1 h, reading"));
    }
    assert_eq!(
        h.get_all_by_label("reading").count(),
        5,
        "a pill in each head"
    );
    no_data(&h);
}

#[test]
fn the_label_is_hidden_under_two_seconds_shown_at_two_and_slow_from_fifteen() {
    let (mut h, clock) = held("Nodes", NODE);
    assert!(h.query_by_label_contains(LABEL).is_none(), "0 s");
    clock.advance(1);
    h.run_steps(2);
    assert!(h.query_by_label_contains(LABEL).is_none(), "1 s");
    clock.advance(1);
    h.run_steps(2);
    h.get_by_label(&format!("{LABEL} 2 s"));
    clock.advance(13);
    h.run_steps(2);
    h.get_by_label(&format!("{LABEL} 15 s. No answer from the API server yet"));
}

#[test]
fn the_count_runs_from_the_query_not_from_when_the_tab_was_drawn() {
    // The pod tab: the query goes out at 0 s. The tab is left (another tab is shown) for 20 s, a
    // time in which nothing is drawn, and shown again: the wait is 20 s, not 0 s.
    let (mut h, clock) = held("Pods", GATEWAY);
    h.get_by_label("Overview tab").click();
    h.run_steps(6);
    assert!(h.query_by_label(REGION).is_none(), "the tab is not shown");
    clock.advance(20);
    h.run_steps(6);
    h.get_by_label("Metrics tab").click();
    h.run_steps(3);
    h.get_by_label(&format!("{LABEL} 20 s. No answer from the API server yet"));
}

#[test]
fn a_range_change_is_a_new_question_so_it_shows_the_skeleton_and_counts_again() {
    let (mut h, clock, hold) = answered_then_held("Nodes", NODE);
    h.get_by_label("latest 1240m");
    hold.store(true, Ordering::SeqCst);
    clock.advance(30);
    pick(&mut h, "6 h");
    // The drawn 1 h series is gone: the 6 h answer is another question.
    h.get_by_label(REGION);
    h.get_by_label("CPU used, 6 h, reading");
    no_data(&h);
    // Asked at 30 s: the wait is counted from then, not from the first read at 0 s.
    assert!(
        h.query_by_label_contains(LABEL).is_none(),
        "0 s into the new wait"
    );
    clock.advance(2);
    h.run_steps(2);
    h.get_by_label(&format!("{LABEL} 2 s"));
}

#[test]
fn the_pod_tab_shows_the_skeleton_on_a_range_change_too() {
    let (mut h, _clock, hold) = answered_then_held("Pods", GATEWAY);
    hold.store(true, Ordering::SeqCst);
    pick(&mut h, "24 h");
    h.get_by_label(REGION);
    h.get_by_label("CPU, 24 h, reading");
    no_data(&h);
}

/// Away and back within one step, so the answer is the cached one and offers Read again.
fn cached_node() -> (H, Arc<TestClock>, Arc<AtomicBool>) {
    let (backend, hold) = switched(&PromScenario::demo());
    let (mut h, clock) = app_over(backend, used());
    open_metrics(&mut h, "Nodes", NODE);
    pick(&mut h, "6 h");
    wait_for(&mut h, "step 90 s, 241 points");
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, "step 15 s, 241 points");
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    (h, clock, hold)
}

#[test]
fn a_read_again_of_the_same_range_keeps_the_drawn_series_until_the_new_answer() {
    let (mut h, _clock, hold) = cached_node();
    hold.store(true, Ordering::SeqCst);
    h.get_by_label("Read again").click();
    h.run_steps(4);
    // Same range: nothing is cleared for a refresh (rule 1). The series and the sampled lines
    // that were drawn stay, and no skeleton replaces them.
    assert!(h.query_by_label(REGION).is_none(), "no skeleton");
    assert_eq!(
        count(
            &h,
            "read 40 s ago, cached (kept for one step, 90 s) \u{b7} step 90 s, 241 points"
        ),
        2,
        "Wave 19 (U13): the shared line once, the Pods chart's own line once"
    );
    // The answer lands: the new series replaces them, no longer cached.
    hold.store(false, Ordering::SeqCst);
    wait_for(&mut h, "sampled 08:00 \u{b7} step 90 s, 241 points");
    assert!(h.query_by_label_contains("Cached result").is_none());
    assert!(h.query_by_label(REGION).is_none());
}

#[test]
fn a_read_again_of_the_same_range_keeps_the_drawn_pod_charts() {
    let (backend, hold) = switched(&PromScenario::demo());
    let (mut h, clock) = app_over(backend, used());
    open_metrics(&mut h, "Pods", GATEWAY);
    pick(&mut h, "6 h");
    wait_for(&mut h, "step 90 s, 241 points");
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, "step 15 s, 241 points");
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    hold.store(true, Ordering::SeqCst);
    h.get_by_label("Read again").click();
    h.run_steps(4);
    assert!(h.query_by_label(REGION).is_none(), "no skeleton");
    assert_eq!(
        count(
            &h,
            "cached (kept for one step, 90 s) \u{b7} step 90 s, 241 points"
        ),
        2,
        "Wave 19 (U13): the four cAdvisor charts' shared line and restarts' own line stay drawn"
    );
}

fn reduced(screen: &str, row: &str) -> H {
    let settings = Settings {
        reduce_motion: ReduceMotion::Reduce,
        ..used()
    };
    let (mut h, _clock) = app_over(holding_ranges(&PromScenario::demo()), settings);
    open_metrics(&mut h, screen, row);
    wait_for(&mut h, REGION);
    h
}

#[test]
fn reduce_motion_gives_the_chart_skeleton_the_pulse() {
    let h = reduced("Nodes", NODE);
    assert_eq!(skeleton::env(&h.ctx).motion, Motion::Pulse);
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(100))
    );
}

#[test]
fn a_chart_skeleton_asks_for_a_repaint_every_33_ms() {
    let (mut h, _clock) = held("Nodes", NODE);
    h.run_steps(2);
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(33))
    );
}

#[test]
fn the_landed_data_asks_for_no_skeleton_repaint() {
    let (mut h, _clock, _hold) = answered_then_held("Nodes", NODE);
    h.run_steps(3);
    assert_eq!(skeleton::requested_repaint(&h.ctx), None);
}
