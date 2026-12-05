//! The Wave 6 wiring driven through the whole app over the demo fixtures: the two sidebar
//! entries, `H` and `T`, the palette, and the placeholder bodies.
//! provenance: derived from docs/plans/wave-6.md ("kubecortex-app wiring") and the mock
//! (`design/mock/index.html`: the Go-to keys `["H","Helm"]` and `["T","Topology"]`, and the hover
//! text of Install chart and Upgrade in `SCREENS.helm`).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::FixtureBackend;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The demo with staging-eu open (it has the mock's Helm releases).
fn staging() -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn on_helm(h: &H) -> bool {
    shown(h, "Helm storage has no watch")
}

// The marker for "the Topology screen is open" is the freshness line's subject, "the topology",
// which the screen draws for every outcome that has a feed (graph, empty, no access,
// unsupported). It was the card title "Topology cannot be drawn here" while the step-0 stub of
// `topology_view` answered Unsupported; with the engine merged (task H3) that card is only one of
// the outcomes, so the marker moved to the line all of them draw.
fn on_topology(h: &H) -> bool {
    shown(h, "the topology")
}

fn click_sidebar(h: &mut H, title: &str) {
    let entry = h.get_all_by_label(title).next().expect("a sidebar entry");
    entry.scroll_to_me();
    h.run_steps(3);
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .click();
    h.run_steps(2);
}

#[test]
fn the_sidebar_opens_helm_releases_and_topology() {
    let mut h = staging();
    click_sidebar(&mut h, "Helm releases");
    wait_until(&mut h, "the Helm releases screen", on_helm);
    click_sidebar(&mut h, "Topology");
    wait_until(&mut h, "the Topology placeholder", on_topology);
    assert!(!on_helm(&h));
}

#[test]
fn h_and_t_open_the_screens() {
    let mut h = staging();
    h.key_press(egui::Key::H);
    wait_until(&mut h, "the Helm releases screen", on_helm);
    h.key_press(egui::Key::T);
    wait_until(&mut h, "the Topology placeholder", on_topology);
}

#[test]
fn the_palette_lists_and_opens_both_screens() {
    let mut h = staging();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    assert!(shown(&h, "Helm releases"));
    assert!(shown(&h, "Topology"));
}

#[test]
fn the_helm_screen_reads_the_release_list() {
    // provenance: the demo's staging-eu has the mock's four releases, so the read succeeds and
    // the freshness line says when the snapshot was taken (engine text, `shell::freshness_line`).
    let mut h = staging();
    h.key_press(egui::Key::H);
    wait_until(&mut h, "the read", |h| shown(h, "Snapshot taken"));
}

#[test]
fn install_and_upgrade_are_drawn_disabled() {
    // provenance: the mock's SCREENS.helm draws Install chart and Upgrade disabled with the hover
    // text in `screens::helm::{INSTALL_HOVER, UPGRADE_HOVER}` (checked against the mock's text).
    let mut h = staging();
    h.key_press(egui::Key::H);
    wait_until(&mut h, "the Helm releases screen", on_helm);
    // Upgrade is in the release's side pane, which a click on its row opens; its label leads with
    // an icon.
    wait_until(&mut h, "the releases", |h| shown(h, "edge-proxy"));
    h.get_by_label("edge-proxy").click();
    wait_until(&mut h, "the Upgrade button", |h| shown(h, "Upgrade"));
    for title in ["Install chart", "Upgrade"] {
        let node = h
            .query_all_by_label_contains(title)
            .next()
            .expect("the button");
        assert!(node.accesskit_node().is_disabled(), "{title} is enabled");
    }
    assert_eq!(
        crate::screens::Screens::helm_hover_texts(),
        [
            "Install needs chart repositories and the network. It is built in a later wave.",
            "Upgrade needs chart repositories and the network. It is built in a later wave.",
        ]
    );
}

#[test]
fn the_topology_screen_draws_the_engines_answer() {
    // Renamed from `the_topology_placeholder_says_the_engine_is_not_built`: that pinned the
    // step-0 stub's reason ("the topology engine is not built yet"), which the real
    // `kubecortex_api::topology_view` (task H3) no longer gives. The staging fixture context has
    // workloads, so the engine answers a graph; its header names the objects, as the engine's
    // summary counts them.
    let mut h = staging();
    h.key_press(egui::Key::T);
    wait_until(&mut h, "the graph", |h| shown(h, "objects and"));
    assert!(!shown(&h, "the topology engine is not built yet"));
}

#[test]
fn a_topology_still_connecting_is_drawn_as_connecting_and_not_as_live_or_empty() {
    // provenance: mock state "Topology: connecting (Ingresses, EndpointSlices not answered)":
    // the freshness line says "Connecting for ..." (not Live), the card says "Connecting to
    // staging-eu" and names what it still waits for, and the screen claims neither "No workloads"
    // nor a graph. The fixture script reports what the KubeCortex merge reports while two of the six
    // watches have not answered (`pending`, and a partial scope naming them), then holds.
    use kubecortex_api::{FixtureBackend, HelmScenario, Step};
    use kubecortex_core::{ResultScope, TopologyInputs};
    let mut scenario = HelmScenario::mock();
    scenario.topology = vec![
        Step::Rows(
            vec![TopologyInputs {
                pending: vec!["Ingress".to_owned(), "EndpointSlice".to_owned()],
                ..TopologyInputs::default()
            }],
            ResultScope::Partial {
                missing: vec![
                    "Ingress: still connecting".to_owned(),
                    "EndpointSlice: still connecting".to_owned(),
                ],
            },
        ),
        Step::Hang,
    ];
    let clock = Arc::new(TestClock::default());
    let backend = FixtureBackend::demo_with_helm(&scenario);
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.key_press(egui::Key::T);
    wait_until(&mut h, "the connecting card", |h| {
        shown(h, "Still waiting for Ingresses and EndpointSlices.")
    });
    // Wave 18: the region is a skeleton named for what is read; the kinds still waited for stay.
    assert!(shown(&h, "Loading the topology from staging-eu"));
    assert!(shown(&h, "Connecting for"));
    assert!(!shown(&h, "Live, watching the topology"));
    assert!(!shown(&h, "No workloads"));
    assert!(!shown(&h, "objects and"));
}

#[test]
fn choose_namespaces_on_the_empty_topology_opens_the_scope_list() {
    // provenance: mock topology "empty" has a "Choose namespaces" button (`data-act="ns"`) that
    // opens the namespace scope list, the list the scope chip opens. The script answers every
    // kind readable and nothing in scope, which is the engine's NoWorkloads. The list's "all 6 in
    // scope" is drawn only by the open popup (the chip's own label is a button).
    use kubecortex_api::{FixtureBackend, HelmScenario, Step};
    use kubecortex_core::{ResultScope, TopologyInputs};
    let mut scenario = HelmScenario::mock();
    scenario.topology = vec![
        Step::Rows(vec![TopologyInputs::default()], ResultScope::Complete),
        Step::Hang,
    ];
    let clock = Arc::new(TestClock::default());
    let backend = FixtureBackend::demo_with_helm(&scenario);
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.key_press(egui::Key::T);
    wait_until(&mut h, "the empty state", |h| shown(h, "No workloads in"));
    assert!(!shown(&h, "Loading namespaces"));
    assert!(h.query_all_by_label("all 6 in scope").next().is_none());
    h.get_by_label("Choose namespaces").click();
    wait_until(&mut h, "the scope list", |h| {
        h.query_all_by_label("all 6 in scope").next().is_some()
    });
}
