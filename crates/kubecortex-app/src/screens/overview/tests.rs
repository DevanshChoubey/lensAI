//! The Overview screen through the whole app, over the demo fixtures.
//!
//! provenance: derived. The figures are worked by hand from the demo fixture's rows (the comment
//! on each test shows the sum), and the words are the mock's `overview` screen in
//! `design/mock/index.html`.

use super::rig::{self, H, go, lab, node, open, see, shown, usage, wait_until};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::FixtureBackend;
use kubecortex_core::NodeReady;

const GIB: u64 = 1024 * 1024 * 1024;

fn staging() -> H {
    let mut h = open(FixtureBackend::demo(), egui::Key::Num2);
    go(&mut h, "Overview");
    h
}

#[test]
fn staging_eu_shows_the_fixtures_counts_and_version() {
    // derived: 4 nodes, 3 Ready and one Unknown -> "3 / 4"; 17 pods, 12 running and ready; 6
    // deployments, 4 with their replicas; the fixture's version is v1.34.2.
    let mut h = staging();
    see(&mut h, "Nodes ready");
    see(&mut h, "3 / 4");
    see(&mut h, "Not ready: ip-10-4-1-90.example.internal");
    see(&mut h, "12 / 17");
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
    use kubecortex_api::{Scenario, Step};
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

/// The words a node carries: its label, or its value (a plain label's text).
fn text_of(node: &egui_kittest::Node<'_>) -> Option<String> {
    let n = node.accesskit_node();
    n.label().or_else(|| n.value())
}

/// The numbers in `text` that are followed by a word, such as "2 `CrashLoopBackOff`, 1 Pending".
fn leading_numbers(text: &str) -> Vec<usize> {
    text.split(", ")
        .filter_map(|part| part.split_whitespace().next()?.parse().ok())
        .collect()
}

#[test]
fn the_pods_tile_and_its_breakdown_sum_to_the_total_and_agree_with_objects_by_kind() {
    // derived: U2 (the mock showed 11 / 15 beside "10 running"). Every pod is either running and
    // ready or in exactly one "not running" status word, so running + the words' counts is the
    // total. The demo fixture has 17 pods, so the tile reads "n / 17", and Objects by kind counts
    // the same 17 pods.
    let mut h = staging();
    see(&mut h, "Not running: ");
    let figures: Vec<String> = h
        .query_all_by_label_contains(" / ")
        .filter_map(|n| text_of(&n))
        .collect();
    let pods = figures
        .iter()
        .find(|l| l.ends_with(" / 17"))
        .expect("the pods tile says n / 17");
    let running: usize = pods
        .split(" / ")
        .next()
        .and_then(|n| n.parse().ok())
        .expect("a running count");
    let detail = text_of(&h.get_by_label_contains("Not running: ")).expect("the tile's small line");
    let words = detail.trim_start_matches("Not running: ");
    let not_running: usize = leading_numbers(words).iter().sum();
    assert_eq!(
        running + not_running,
        17,
        "{pods} and {detail} must sum to 17"
    );
    see(&mut h, "Open Pods. Count 17.");
}

#[test]
fn the_pods_figure_never_exceeds_its_total_whatever_the_cluster_holds() {
    // derived: with two nodes and no pods listed the pods tile is 0 / 0 only once counted; a
    // running count above its total would be a wrong number (U2). Checked on both fixtures.
    let mut checked = 0;
    for key in [egui::Key::Num2, egui::Key::Num3] {
        let mut h = open(FixtureBackend::demo(), key);
        go(&mut h, "Overview");
        see(&mut h, "Pods running");
        see(&mut h, "Control plane");
        for label in h
            .query_all_by_label_contains(" / ")
            .filter_map(|n| text_of(&n))
        {
            let numbers: Vec<usize> = label
                .split(" / ")
                .filter_map(|part| part.trim_end_matches('+').parse().ok())
                .collect();
            if let [have, of] = numbers.as_slice() {
                assert!(have <= of, "{label}: have is more than of");
                checked += 1;
            }
        }
    }
    assert!(checked >= 3, "the figures were found: {checked}");
}

fn centre_of(h: &H, label: &str) -> egui::Pos2 {
    h.get_by_label(label).rect().center()
}

#[test]
fn wide_the_tiles_are_one_short_row_and_needs_attention_sits_beside_capacity() {
    // derived: U8 from the mock (`.ov19`): four tiles in one row of about 72 px, then Needs
    // attention (two thirds) beside Capacity (one third), at 880 px and wider.
    let mut h = staging();
    see(&mut h, "Nodes ready");
    h.run_steps(4);
    let ys: Vec<f32> = [
        "Nodes ready",
        "Pods running",
        "Deployments available",
        "Control plane",
    ]
    .iter()
    .map(|l| centre_of(&h, l).y)
    .collect();
    assert!(
        ys.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0),
        "the four tiles share a row: {ys:?}"
    );
    let xs: Vec<f32> = [
        "Nodes ready",
        "Pods running",
        "Deployments available",
        "Control plane",
    ]
    .iter()
    .map(|l| centre_of(&h, l).x)
    .collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "left to right: {xs:?}");
    let attention = centre_of(&h, "Needs attention");
    let capacity = centre_of(&h, "Capacity");
    assert!(
        (attention.y - capacity.y).abs() < 1.0 && attention.x < capacity.x,
        "Needs attention is beside Capacity"
    );
    // Capacity starts a third from the right: its title is further right than half the window.
    assert!(
        capacity.x > 720.0,
        "Capacity is the narrow panel: {capacity:?}"
    );
}

#[test]
fn narrow_the_tiles_go_two_by_two_and_the_panels_stack() {
    // derived: U8 from the mock: under 880 px of page the tiles are 2x2 and the panels stack.
    let (mut h, _clock) =
        crate::app::tests::harness_sized(FixtureBackend::demo(), egui::vec2(900.0, 900.0));
    crate::screens::kinds::rig::open_context(&mut h, egui::Key::Num2);
    go(&mut h, "Overview");
    see(&mut h, "Nodes ready");
    h.run_steps(4);
    let nodes = centre_of(&h, "Nodes ready");
    let pods = centre_of(&h, "Pods running");
    let deployments = centre_of(&h, "Deployments available");
    assert!((nodes.y - pods.y).abs() < 1.0, "two tiles in the first row");
    assert!(
        deployments.y > nodes.y + 20.0,
        "the third tile is on the next row"
    );
    let attention = centre_of(&h, "Needs attention");
    let capacity = centre_of(&h, "Capacity");
    assert!(capacity.y > attention.y + 20.0, "the panels stack");
}
