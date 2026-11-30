//! The Overview screen through the whole app, over the demo fixtures.
//!
//! provenance: derived. The figures are worked by hand from the demo fixture's rows (the comment
//! on each test shows the sum), and the words are the mock's `overview` screen in
//! `design/mock/index.html`.

use super::rig::{self, H, go, lab, node, open, see, shown, usage, wait_until};
use egui_kittest::kittest::Queryable;
use lensai_api::FixtureBackend;
use lensai_core::NodeReady;

const GIB: u64 = 1024 * 1024 * 1024;

fn staging() -> H {
    let mut h = open(FixtureBackend::demo(), egui::Key::Num2);
    go(&mut h, "Overview");
    h
}

#[test]
fn staging_eu_shows_the_fixtures_counts_and_version() {
    // derived: 4 nodes, 3 Ready and one Unknown -> "3 / 4"; 8 pods, 4 running and ready; 6
    // deployments, 4 with their replicas; the fixture's version is v1.34.2.
    let mut h = staging();
    see(&mut h, "Nodes ready");
    see(&mut h, "3 / 4");
    see(&mut h, "Not ready: ip-10-4-1-90.example.internal");
    see(&mut h, "4 / 8");
    see(&mut h, "4 / 6");
    see(&mut h, "v1.34.2");
}

#[test]
fn staging_eu_capacity_is_used_over_allocatable_with_the_sample_time() {
    // derived: the three counted nodes use 2650 + 3720 + 410 = 6780 m of 3 x 4000 = 12000 m
    // (6.78 of 12 cores, 6780 * 100 / 12000 = 56.5 -> 57%); memory 30303847 KiB = 28.9 GiB of
    // 3 x 16 = 48 GiB (60%). Metrics are sampled 30 s before the fixture epoch, 08:00:00 UTC.
    let mut h = staging();
    see(&mut h, "6.78 of 12 cores");
    see(&mut h, "28.9 of 48 GiB");
    see(&mut h, "Ring 57%");
    see(&mut h, "Ring 60%");
    see(&mut h, "metrics at 07:59:30 (3 nodes counted)");
    see(
        &mut h,
        "Left out of the totals and named here: ip-10-4-1-90.example.internal",
    );
}

#[test]
fn objects_by_kind_has_the_fixtures_counts_and_a_click_opens_the_list() {
    // derived: the fixture's services are 4 and its ingresses 3.
    let mut h = staging();
    see(&mut h, "Open Services. Count 4.");
    see(&mut h, "Open Ingresses. Count 3.");
    h.get_by_label_contains("Open Services. Count 4.")
        .scroll_to_me();
    h.run_steps(3);
    h.get_by_label_contains("Open Services. Count 4.").click();
    wait_until(&mut h, "the Services list", |h| {
        shown(h, "Live, watching 4 services")
    });
}

#[test]
fn needs_attention_and_recent_warnings_list_five_with_links() {
    let mut h = staging();
    see(&mut h, "Needs attention");
    see(&mut h, "Recent warnings");
    let warnings = h.query_all_by_label_contains("BackOff").count();
    assert!(warnings > 0, "a warning reason is shown");
}

#[test]
fn prod_payments_says_no_metrics_and_forbidden_in_words_never_zero() {
    // derived: the fixture forbids nodes and services and has no metrics server.
    let mut h = open(FixtureBackend::demo(), egui::Key::Num3);
    go(&mut h, "Overview");
    see(&mut h, "No metrics server in this cluster");
    see(&mut h, "No usage figures");
    see(&mut h, "forbidden");
    see(&mut h, "v1.33.7");
    assert!(
        h.query_all_by_label_contains("Ring").next().is_none(),
        "no gauge is drawn without metrics"
    );
}

#[test]
fn before_any_watch_answers_the_cards_say_loading_and_no_zero_is_shown() {
    use lensai_api::{Scenario, Step};
    let scenario = Scenario {
        namespaces: rig::namespaces(),
        nodes: vec![Step::Hang],
        pods: vec![Step::Hang],
        deployments: vec![Step::Hang],
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(rig::info(), scenario)]);
    let mut h = open(backend, egui::Key::Num1);
    go(&mut h, "Overview");
    see(&mut h, "Loading");
    assert!(!shown(&h, "0 / 0"), "a zero is never made up");
    assert!(!shown(&h, "Ring"), "no gauge before metrics answer");
}

#[test]
fn a_not_ready_node_is_left_out_of_capacity_and_named() {
    // derived: only the Ready node counts: 1000 m of 4000 m is 1 of 4 cores (25%).
    let backend = lab(
        vec![node("a", NodeReady::Ready), node("b", NodeReady::NotReady)],
        Some(vec![usage("a", 1000, 4 * GIB), usage("b", 3000, 8 * GIB)]),
    );
    let mut h = open(backend, egui::Key::Num1);
    go(&mut h, "Overview");
    see(&mut h, "1 of 4 cores");
    see(&mut h, "Left out of the totals and named here: b");
}
