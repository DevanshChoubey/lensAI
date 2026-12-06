//! Wave 14: the compact list header and the list filter, driven through the whole app over the
//! demo fixtures (rule E4: no network, no wall clock). All names are the fixture's, fictional
//! (rule E7).
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html`,
//! `header`, `freshParts`, `lfField`, `lfMatch`, `noMatch`, the capture keydown handler and the
//! namespace picker's `#nsq` field; shots in `design/mock-shots-w14/`; notes in
//! `design/mock/NOTES.md`, "Compact list header and list filter"). Counts are hand-derived from the
//! demo's `staging-eu` rows (`kubecortex-api` `fixture_backend/demo.rs`): 17 pods, 3 of them named
//! `payments-gateway-...` and 2 more (`fraud-score-...`) in the `payments` namespace; 6 namespaces.

use super::tests::{harness_sized, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_core::{
    ContextInfo, NamespacePhase, NamespaceRow, PodPhase, PodRow, ReadyCount, ResultScope,
};
use std::time::Duration;

type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Opens `staging-eu` (Alt+2), then the Pods screen, and waits for its 17 live pods.
fn staging_pods() -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces", |h| has_label(h, "Live, watching"));
    open(&mut h, "Pods");
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h
}

/// Clicks the first widget labelled `name` (the sidebar entry or the tab).
fn open(h: &mut H, name: &str) {
    h.get_all_by_label(name)
        .next()
        .expect("a sidebar entry or tab")
        .click();
    h.run_steps(3);
}

/// Opens `screen` through the Go to palette.
fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    // The palette's field has the keyboard; the list's filter is the other text field.
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the palette's field")
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Presses `/` and types `text` into the list filter.
fn filter(h: &mut H, label: &str, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    h.get_by_label(label).type_text(text);
    h.run_steps(3);
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn centre_y(h: &H, label: &str) -> f32 {
    h.get_by_label(label).rect().center().y
}

fn ticked(h: &H, name: &str) -> bool {
    h.get_by_label(&format!("Select {name}"))
        .accesskit_node()
        .toggled()
        == Some(egui::accesskit::Toggled::True)
}

#[test]
fn the_header_is_one_row_with_the_filter_and_the_freshness_state() {
    let h = staging_pods();
    // The filter field, the namespace chip and the freshness state sit on the title's row
    // (`.vh-top`, `min-height:30px`): their centres are within a few points of each other.
    let row = centre_y(&h, "Namespace scope: All namespaces");
    let field = centre_y(&h, "Filter pods");
    let state = h
        .get_by_label_contains("Live, watching 17 pods")
        .rect()
        .center()
        .y;
    assert!((field - row).abs() < 8.0, "filter {field} vs chips {row}");
    assert!(
        (state - row).abs() < 8.0,
        "freshness {state} vs chips {row}"
    );
    // The plain group crumb ("Workloads") is dropped: the sidebar and the tab already say it.
    assert!(h.query_by_label("Workloads").is_none());
    // The table starts higher. provenance: observed, KubeCortex AI main at 8c0b0fc (2026-11-30) in this
    // harness at 1440x900: the "Restarts" column title's top was at y 251 under the old
    // three-line header. The mock saves 57 points on Pods (design/mock-shots-w14); this asks for
    // at least 50.
    let table = h.get_by_label("Restarts").rect().top();
    assert!(table <= 201.0, "table header at {table}");
}

#[test]
fn the_accessible_name_of_the_freshness_state_is_the_whole_sentence() {
    // The short form is painted; the name keeps every word, so a screen reader hears the same.
    let h = staging_pods();
    h.get_by_label("Live, watching 17 pods");
}

#[test]
fn slash_focuses_the_filter_and_typing_matches_name_or_namespace_with_a_count() {
    let mut h = staging_pods();
    filter(&mut h, "Filter pods", "payments");
    assert!(h.ctx.text_edit_focused(), "/ put the cursor in the field");
    // Three pods named payments-gateway-..., and two named fraud-score-... in the payments
    // namespace (the list spans namespaces: scope All).
    h.get_by_label("payments-gateway-66b4d7c8f-lm5sd");
    h.get_by_label("payments-gateway-66b4d7c8f-x2v9p");
    h.get_by_label("payments-gateway-5f8c9d7b6-tk4vn");
    h.get_by_label("fraud-score-0");
    h.get_by_label("fraud-score-1");
    assert!(h.query_by_label("cart-worker-5c8b7f9d4-hh2lz").is_none());
    h.get_by_label("5 of 17");
    h.get_by_label("Clear filter").click();
    h.run_steps(3);
    h.get_by_label("cart-worker-5c8b7f9d4-hh2lz");
    assert!(h.query_by_label("5 of 17").is_none());
}

#[test]
fn escape_clears_the_filter_then_leaves_it_then_reaches_the_pane() {
    let mut h = staging_pods();
    h.get_by_label("cart-worker-5c8b7f9d4-hh2lz").click();
    h.run_steps(3);
    h.get_by_label("Close pod");
    filter(&mut h, "Filter pods", "cart");
    h.get_by_label("1 of 17");
    // First Esc: the text goes, the cursor stays, the pane stays.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("1 of 17").is_none());
    h.get_by_label("payments-gateway-66b4d7c8f-lm5sd");
    assert!(h.ctx.text_edit_focused(), "the first Esc keeps the cursor");
    h.get_by_label("Close pod");
    // Second Esc: the field lets go; the pane is still open.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(
        !h.ctx.text_edit_focused(),
        "the second Esc leaves the field"
    );
    h.get_by_label("Close pod");
    // Only now does Esc reach the list's own keys: the pane closes.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close pod").is_none());
}

#[test]
fn a_filter_that_hides_every_row_says_so_with_the_total_and_a_clear_button() {
    let mut h = staging_pods();
    filter(&mut h, "Filter pods", "zzz");
    h.get_by_label_contains("No pods match \u{201c}zzz\u{201d}");
    h.get_by_label_contains("The list has 17 pods");
    // One in the field, one in the card.
    assert_eq!(h.get_all_by_label("Clear filter").count(), 2);
    h.get_all_by_label("Clear filter")
        .last()
        .expect("the card's button")
        .click();
    h.run_steps(3);
    h.get_by_label("cart-worker-5c8b7f9d4-hh2lz");
}

/// One context named `lab` whose pod list is empty and complete.
fn empty_lab() -> FixtureBackend {
    let info = ContextInfo {
        id: kubecortex_core::ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let namespaces = vec![Step::Rows(
        vec![NamespaceRow {
            name: "web".to_owned(),
            phase: NamespacePhase::Active,
            created: fixture_epoch().checked_sub(Duration::from_hours(48)),
        }],
        ResultScope::Complete,
    )];
    let pods: Vec<Step<PodRow>> = vec![Step::Rows(Vec::new(), ResultScope::Complete)];
    let scenario = Scenario {
        namespaces,
        pods,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

#[test]
fn an_empty_list_keeps_its_own_words_whatever_the_filter_says() {
    let (mut h, _clock) = harness_sized(empty_lab(), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces", |h| has_label(h, "Live, watching"));
    open(&mut h, "Pods");
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 0 pods")
    });
    filter(&mut h, "Filter pods", "web");
    // An empty cluster is not a filter miss.
    assert!(
        !shown(&h, "No pods match"),
        "no 'No pods match' over an empty list"
    );
    assert!(shown(&h, "No pods"), "the empty state is still there");
}

#[test]
fn select_all_ticks_only_the_rows_the_filter_shows() {
    let mut h = staging_pods();
    filter(&mut h, "Filter pods", "payments");
    h.get_by_label("Select all").click();
    h.run_steps(3);
    h.get_by_label("Clear filter").click();
    h.run_steps(3);
    assert!(ticked(&h, "payments-gateway-66b4d7c8f-lm5sd"));
    assert!(ticked(&h, "payments-gateway-66b4d7c8f-x2v9p"));
    assert!(ticked(&h, "fraud-score-1"));
    assert!(!ticked(&h, "cart-worker-5c8b7f9d4-hh2lz"));
    assert!(!ticked(&h, "edge-proxy-6c9d8f7b4-4m2wx"));
}

#[test]
fn the_filter_belongs_to_its_context_and_screen() {
    let mut h = staging_pods();
    filter(&mut h, "Filter pods", "cart");
    h.get_by_label("1 of 17");
    // Another screen of the same context starts with an empty field.
    open(&mut h, "Deployments");
    wait_until(&mut h, "deployments", |h| {
        has_label(h, "Filter deployments")
    });
    assert!(
        !shown(&h, " of "),
        "no count: the Deployments filter is empty"
    );
    // Another context starts with an empty field too.
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "kind-dev", |h| has_label(h, "Live, watching"));
    open(&mut h, "Pods");
    wait_until(&mut h, "kind-dev pods", |h| {
        shown(h, "hello-web-5d8f7b6c9-4vq2k")
    });
    assert!(
        !shown(&h, " of "),
        "no count: kind-dev's Pods filter is empty"
    );
    // Back on staging-eu's Pods, the text is still there.
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    h.run_steps(3);
    open(&mut h, "Pods");
    wait_until(&mut h, "staging pods", |h| has_label(h, "1 of 17"));
    h.get_by_label("cart-worker-5c8b7f9d4-hh2lz");
    assert!(h.query_by_label("edge-proxy-6c9d8f7b4-4m2wx").is_none());
}

#[test]
fn namespaces_get_the_filter_and_slash() {
    let mut h = staging_pods();
    open(&mut h, "Namespaces");
    wait_until(&mut h, "namespaces", |h| has_label(h, "Filter namespaces"));
    filter(&mut h, "Filter namespaces", "mon");
    h.get_by_label("1 of 6");
    h.get_by_label("monitoring");
    assert!(h.query_by_label("kube-system").is_none());
}

#[test]
fn rollouts_get_the_filter_and_slash_and_a_miss_says_so() {
    let mut h = staging_pods();
    go(&mut h, "Rollouts");
    wait_until(&mut h, "the rollouts", |h| has_label(h, "Filter rollouts"));
    wait_until(&mut h, "the rollout row", |h| shown(h, "checkout-api"));
    filter(&mut h, "Filter rollouts", "zzz");
    h.get_by_label_contains("No rollouts match");
    assert!(!shown(&h, "checkout-api"));
}

#[test]
fn a_delivery_screen_links_back_to_delivery_in_its_header() {
    let mut h = staging_pods();
    go(&mut h, "Rollouts");
    wait_until(&mut h, "the rollouts", |h| has_label(h, "Filter rollouts"));
    h.get_by_label("Go to Delivery").click();
    h.run_steps(4);
    assert_eq!(h.state().current_nav(), Some(NavItem::DeliveryHome));
}

// Wave 20 (N1 to N3): the namespace picker is the list filter field; typing narrows the rows and
// lists the namespaces the text matches, and a tick scopes at once. (Was a separate "Filter the
// namespace list" field in a popup.) Wave 19: the rows are single-choice (radio), as the scope is
// one namespace or all.
#[test]
fn the_namespace_picker_has_a_filter() {
    let mut h = staging_pods();
    filter(&mut h, "Filter pods", "mon");
    wait_until(&mut h, "the namespace list", |h| {
        h.query_by_role_and_label(egui::accesskit::Role::CheckBox, "monitoring")
            .is_some()
    });
    assert!(h.query_by_label("kube-system").is_none());
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "monitoring")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the scope", |h| {
        has_label(h, "Namespace scope: monitoring")
    });
}

#[test]
fn a_dropped_watch_reads_stale_with_its_drop_time_and_reconnect_in_the_header() {
    let info = ContextInfo {
        id: kubecortex_core::ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let pod = PodRow {
        namespace: "web".to_owned(),
        name: "web-1".to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: None,
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    };
    let scenario = Scenario {
        pods: vec![Step::Rows(vec![pod], ResultScope::Complete), Step::Dropped],
        ..Scenario::default()
    };
    let (mut h, _clock) = harness_sized(FixtureBackend::new(vec![(info, scenario)]), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(3);
    open(&mut h, "Pods");
    wait_until(&mut h, "stale pods", |h| has_label(h, "Stale since"));
    // Never live: the state says stale, with the time, on the header row, and ends in its action.
    let row = centre_y(&h, "Filter pods");
    let state = h.get_by_label_contains("Stale since").rect().center().y;
    assert!((state - row).abs() < 8.0, "stale {state} vs filter {row}");
    let action = centre_y(&h, "Reconnect now");
    assert!(
        (action - row).abs() < 8.0,
        "Reconnect now {action} vs filter {row}"
    );
    h.get_by_label("web-1");
}
