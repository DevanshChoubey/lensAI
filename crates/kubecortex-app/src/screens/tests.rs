//! The list screens driven through the whole app over `FixtureBackend` (rule E4: no network, no
//! wall clock). All rows are fictional (rule E7).
//! provenance: derived from design/mock/index.html (contract, F5: `SCREENS.pods`,
//! `partialNotice`, `.empty`, the forbidden secrets screen) and rules A1, A3, A7, D10. Ages are
//! hand-derived from kubectl's `HumanDuration` (3h12m is under 8 hours, so hours and minutes).

use crate::app::App;
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_core::{
    ContextId, ContextInfo, NamespacePhase, NamespaceRow, PodPhase, PodRow, QueryErrorKind,
    ReadyCount, ResultScope,
};
use std::time::Duration;

pub(super) type H = Harness<'static, App>;

pub(super) const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

pub(super) fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

pub(crate) fn pod(ns: &str, name: &str, status: &str, restarts: u32) -> PodRow {
    PodRow {
        namespace: ns.to_owned(),
        name: name.to_owned(),
        phase: if status == "Running" {
            PodPhase::Running
        } else {
            PodPhase::Pending
        },
        status: status.to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts,
        node: Some("node-a.example.com".to_owned()),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    }
}

/// One context named `lab` whose pods follow `pods`.
pub(crate) fn lab(pods: Vec<Step<PodRow>>) -> FixtureBackend {
    let namespaces = vec![Step::Rows(
        vec![NamespaceRow {
            name: "web".to_owned(),
            phase: NamespacePhase::Active,
            created: fixture_epoch().checked_sub(Duration::from_hours(48)),
        }],
        ResultScope::Complete,
    )];
    let scenario = Scenario {
        namespaces,
        pods,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info("lab"), scenario)])
}

pub(crate) fn rows(rows: Vec<PodRow>) -> Step<PodRow> {
    Step::Rows(rows, ResultScope::Complete)
}

/// Opens the first listed context and the Pods screen.
fn open_pods(backend: FixtureBackend, key: egui::Key) -> H {
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching") || has_label(h, "Signed out.")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry in the sidebar or tab bar")
        .click();
    h.run_steps(2);
    h
}

fn demo_staging() -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let mut h = open_pods(backend, egui::Key::Num2);
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h
}

#[test]
fn live_pods_show_the_backends_status_words_ready_restarts_and_age() {
    let h = demo_staging();
    // Scope is All, so the namespace column is there; the window is wide enough for Node.
    for header in [
        "Name",
        "Namespace",
        "Status",
        "Ready",
        "Restarts",
        "Node",
        "Age",
    ] {
        h.get_by_label(header);
    }
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp");
    h.get_by_label("ImagePullBackOff");
    h.get_by_label("Pending");
    // Two CrashLoopBackOff pods and one ImagePullBackOff; the word is the backend's, not ours.
    assert_eq!(h.get_all_by_label("CrashLoopBackOff").count(), 2);
    assert_eq!(h.get_all_by_label("Running").count(), 13);
    h.get_all_by_label("3h12m")
        .next()
        .expect("age of the checkout pods");
    h.get_by_label("17");
    h.get_all_by_label("2/2")
        .next()
        .expect("ready of checkout-api");
    // ledger-sync-api, fraud-score-1, the two new payments-gateway pods and the node-exporter of
    // the unreachable node are 0 of 1 ready.
    assert_eq!(h.get_all_by_label("0/1").count(), 5);
}

#[test]
fn a_forbidden_list_is_the_forbidden_state_and_never_a_table() {
    let forbidden = Step::Failed(
        QueryErrorKind::Forbidden,
        "pods is forbidden: the user cannot list resource \"pods\"".to_owned(),
    );
    let h = open_pods(lab(vec![forbidden]), egui::Key::Num1);
    h.get_by_label("You cannot list pods here");
    h.get_by_label_contains("RBAC refusal, not an empty list");
    h.get_by_label_contains("Forbidden.");
    assert!(h.query_by_label("Restarts").is_none());
    assert!(h.query_by_label("Name").is_none());
}

#[test]
fn a_partial_list_has_a_banner_naming_what_is_missing_and_still_shows_rows() {
    let backend = FixtureBackend::demo();
    let h = open_pods(backend, egui::Key::Num3);
    // prod-payments: billing-secure is forbidden, three pods came back.
    h.get_by_label("Partial list: 1 could not be read");
    // The banner and the freshness line both name it.
    // Once, as a chip in the banner; the freshness line does not repeat it.
    h.get_by_label("namespace billing-secure (forbidden)");
    assert!(h.query_by_label_contains("Partial: ").is_none());
    h.get_by_label_contains("Live, watching 3 pods");
    h.get_by_label("fraud-score-0");
    h.get_by_label("Restarts");
}

#[test]
fn an_empty_list_says_none_in_scope_and_draws_no_table() {
    let h = open_pods(lab(vec![rows(Vec::new())]), egui::Key::Num1);
    // Wave 19, U23: the empty state agrees with the scope chip (was: "No pods in this cluster").
    h.get_by_label("No pods in lab");
    h.get_by_label_contains("This is all namespaces, not a filter.");
    h.get_by_label_contains("The watch is connected and");
    assert!(h.query_by_label("Restarts").is_none());
}

#[test]
fn a_watch_that_has_not_answered_is_connecting_not_an_empty_table() {
    let h = open_pods(lab(vec![Step::Hang]), egui::Key::Num1);
    // Wave 18: a skeleton under the list's real headers (so "Restarts" is a header now); the
    // header line still counts the wait.
    h.get_by_label("Loading pods from lab");
    h.get_by_label_contains("Connecting for 0s");
    assert!(h.query_by_label_contains("No pods in").is_none());
}

#[test]
fn a_signed_out_context_shows_the_sign_in_state_for_pods() {
    let h = open_pods(FixtureBackend::demo(), egui::Key::Num4);
    h.get_by_label("Sign in to edge-lab again");
    assert!(h.query_by_label("Restarts").is_none());
}

#[test]
fn an_unsupported_list_names_the_reason() {
    let h = open_pods(
        lab(vec![Step::Unsupported(
            "pods need the core API group".to_owned(),
        )]),
        egui::Key::Num1,
    );
    h.get_by_label("Listing pods is not supported here");
    h.get_by_label("pods need the core API group");
}

#[test]
fn a_stale_list_keeps_its_rows_and_the_line_says_stale() {
    let pods = vec![rows(vec![pod("web", "web-1", "Running", 0)]), Step::Dropped];
    let h = open_pods(lab(pods), egui::Key::Num1);
    h.get_by_label("web-1");
    h.get_by_label_contains("Stale since");
}

#[test]
fn clicking_a_row_selects_it_by_namespace_and_name() {
    let pods = vec![rows(vec![
        pod("web", "web-1", "Running", 0),
        pod("web", "web-2", "Running", 0),
    ])];
    let mut h = open_pods(lab(pods), egui::Key::Num1);
    assert_eq!(h.state().selected_pod(), None);
    h.get_by_label("web-2").click();
    h.run_steps(2);
    assert_eq!(h.state().selected_pod(), Some(("web", "web-2")));
}

#[test]
fn a_header_click_sorts_and_the_ties_keep_namespace_then_name_order() {
    let pods = vec![rows(vec![
        pod("b", "zz-pod", "Running", 0),
        pod("a", "mm-pod", "Running", 0),
        pod("b", "aa-pod", "Running", 0),
        pod("a", "bb-pod", "Pending", 0),
    ])];
    let mut h = open_pods(lab(pods), egui::Key::Num1);
    let names = |h: &H| -> Vec<String> {
        ["bb-pod", "mm-pod", "aa-pod", "zz-pod"]
            .iter()
            .map(|s| (*s).to_owned())
            .filter(|s| h.query_by_label(s).is_some())
            .collect()
    };
    assert_eq!(names(&h).len(), 4);
    h.get_by_label("Status").click();
    h.run_steps(2);
    // Status ascending: Pending before Running; inside Running, namespace a, then b by name.
    assert_eq!(top_to_bottom(&h), ["bb-pod", "mm-pod", "aa-pod", "zz-pod"]);
    h.get_by_label("Status").click();
    h.run_steps(2);
    // Descending reverses the status only; the tie-break stays namespace then name.
    assert_eq!(top_to_bottom(&h), ["mm-pod", "aa-pod", "zz-pod", "bb-pod"]);
}

/// The four test pods' names ordered by their rows' vertical position.
fn top_to_bottom(h: &H) -> Vec<String> {
    let mut found: Vec<(f32, String)> = ["bb-pod", "mm-pod", "aa-pod", "zz-pod"]
        .iter()
        .filter_map(|name| {
            h.query_by_label(name)
                .map(|n| (n.rect().top(), (*name).to_owned()))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn five_thousand_rows_lay_out_only_the_ones_in_view() {
    let many: Vec<PodRow> = (0..5000)
        .map(|i| pod("load", &format!("load-pod-{i:04}"), "Running", 0))
        .collect();
    let h = open_pods(lab(vec![rows(many)]), egui::Key::Num1);
    h.get_by_label("load-pod-0000");
    let laid_out = h.query_all_by_label_contains("load-pod-").count();
    // 900 px of window less header, chrome and the filter box is about 20 rows of 36 px.
    assert!(laid_out > 5, "some rows are laid out, got {laid_out}");
    assert!(
        laid_out < 60,
        "only visible rows are laid out, got {laid_out}"
    );
    assert!(h.query_by_label("load-pod-4999").is_none());
}

#[test]
fn filtering_by_name_ignores_case_and_a_miss_says_so() {
    let pods = vec![rows(vec![
        pod("web", "Checkout-1", "Running", 0),
        pod("web", "ledger-1", "Running", 0),
    ])];
    let mut h = open_pods(lab(pods), egui::Key::Num1);
    let filter = h.get_by_role(egui::accesskit::Role::TextInput);
    filter.focus();
    h.run_steps(1);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("CHECK");
    h.run_steps(2);
    h.get_by_label("Checkout-1");
    assert!(h.query_by_label("ledger-1").is_none());
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("zzz");
    h.run_steps(2);
    h.get_by_label_contains("No pods match");
}

#[test]
fn picking_a_namespace_restarts_the_pods_watch_in_that_scope_and_drops_the_namespace_column() {
    let mut h = demo_staging();
    h.get_by_label("Namespace scope: All namespaces").click();
    wait_until(&mut h, "the namespace list", |h| {
        has_label(h, "kube-system")
    });
    h.run_steps(3);
    // The pods table also has "checkout" cells; the popup's entry is the last one drawn.
    h.get_all_by_label("checkout")
        .last()
        .expect("the popup entry")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "pods only in checkout", |h| {
        h.query_by_label("payments-gateway-66b4d7c8f-lm5sd")
            .is_none()
            && h.query_by_label("cart-worker-5c8b7f9d4-hh2lz").is_some()
    });
    assert!(h.query_by_label("Namespace").is_none());
}

#[test]
fn namespaces_list_shows_name_phase_pill_and_age() {
    let (mut h, _clock) = harness_sized(FixtureBackend::demo(), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "namespaces", |h| has_label(h, "local-path-storage"));
    h.get_by_label("default");
    assert_eq!(h.get_all_by_label("Active").count(), 4);
    // default was created 6 days before the fixture epoch: 144 h is under 8 days, exactly 6d.
    assert_eq!(h.get_all_by_label("6d").count(), 3);
    h.get_by_label("2d");
}

#[test]
fn a_namespace_link_in_the_pods_table_sets_the_scope_like_the_chip() {
    let mut h = demo_staging();
    // Three pods are in payments (fraud-score-1 and the two gateways); the first link is theirs
    // after the default Namespace sort puts checkout first, so click the last one.
    h.get_all_by_label("payments")
        .last()
        .expect("a payments link")
        .click();
    wait_until(&mut h, "the scope to change", |h| {
        has_label(h, "Namespace scope: payments")
    });
    wait_until(&mut h, "pods only in payments", |h| {
        h.query_by_label("checkout-api-7d9f8c6b5-2xkqp").is_none()
            && h.query_by_label("fraud-score-1").is_some()
    });
}

#[test]
fn a_namespaces_row_click_sets_the_scope() {
    let (mut h, _clock) = harness_sized(FixtureBackend::demo(), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "namespaces", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.get_by_label("ledger-sync").click();
    wait_until(&mut h, "the scope to change", |h| {
        has_label(h, "Namespace scope: ledger-sync")
    });
}

#[test]
fn the_title_has_no_plain_group_crumb_and_the_line_counts_rows() {
    let h = demo_staging();
    // provenance: derived from the approved W14 mock (`header` in design/mock/index.html): a
    // plain group label is dropped, since the sidebar and the tab already say it. This test
    // asserted the crumb above the title before the header became one row.
    assert!(h.query_by_label("Workloads").is_none());
    h.get_by_label("Live, watching 17 pods");
}

#[test]
fn a_node_shows_its_first_dns_label() {
    let h = demo_staging();
    h.get_all_by_label("ip-10-4-1-21")
        .next()
        .expect("short node name");
    assert!(h.query_by_label_contains("example.internal").is_none());
}
