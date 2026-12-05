//! The Deployments screen driven through the whole app over `FixtureBackend` (rule E4: no
//! network, no wall clock). All rows are fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, F5): `DEPLOYS` (the six rows and
//! their ready, up to date, available and age columns, with as many replicas as the demo has pods
//! where all are ready: checkout-api 2/2, 2, 2, 118d; cart-worker 1/1, 1, 1, 90d; payments-gateway 1/3, 2, 1, 240d; ledger-sync-api 0/1, 1, 0, 8m; edge-proxy
//! 1/1, 1, 1, 300d; metrics-relay 1/1, 1, 1, 55d), `SCREENS.deployments` (columns, the Scale and
//! Restart buttons per row) and `kindDetail` (the detail panel), and rules A1 (a forbidden list is
//! not an empty one), A7 (order: the namespace, then the name, whichever way the column runs)
//! and D10. Ages are hand-derived from kubectl's `HumanDuration`. The rollout words are this
//! screen's own copy (`words.rs`); `kubecortex-core` has none.

use crate::app::App;
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, Gate, Scenario, Step, fixture_epoch};
use kubecortex_core::{
    ContextId, ContextInfo, DeploymentRow, DeploymentStrategy, NamespacePhase, NamespaceRow,
    QueryErrorKind, ResultScope, RolloutState,
};
use std::time::Duration;

type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Namespace, then name: the screen's default order (rule A7).
const ORDER: [&str; 6] = [
    "cart-worker",
    "checkout-api",
    "edge-proxy",
    "ledger-sync-api",
    "metrics-relay",
    "payments-gateway",
];

fn open_deployments(backend: FixtureBackend, key: egui::Key) -> H {
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching") || has_label(h, "Signed out.")
    });
    h.get_all_by_label("Deployments")
        .next()
        .expect("a Deployments entry in the sidebar or tab bar")
        .click();
    h.run_steps(2);
    h
}

/// staging-eu of the demo: the six deployments of the mock.
fn demo_staging() -> H {
    let mut h = open_deployments(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        egui::Key::Num2,
    );
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h
}

fn y_of(h: &H, label: &str) -> f32 {
    h.get_by_label(label).rect().min.y
}

fn info(name: &str) -> ContextInfo {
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

/// One context `lab` whose deployments follow `deployments`.
fn lab(deployments: Vec<Step<DeploymentRow>>) -> FixtureBackend {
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
        deployments,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info("lab"), scenario)])
}

fn row(name: &str) -> DeploymentRow {
    DeploymentRow {
        namespace: "web".to_owned(),
        name: name.to_owned(),
        desired: 2,
        ready: 2,
        updated: 2,
        available: 2,
        rollout: RolloutState::Complete,
        paused: false,
        strategy: DeploymentStrategy::Recreate,
        images: vec![
            "registry.example.com/a:1".to_owned(),
            "registry.example.com/b:2".to_owned(),
        ],
        conditions: Vec::new(),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    }
}

#[test]
fn the_list_shows_the_fixtures_deployments_in_namespace_then_name_order() {
    let h = demo_staging();
    for header in [
        "Name",
        "Namespace",
        "Ready",
        "Up to date",
        "Available",
        "Rollout",
        "Age",
    ] {
        h.get_by_label(header);
    }
    let ys: Vec<f32> = ORDER.iter().map(|name| y_of(&h, name)).collect();
    assert!(
        ys.windows(2).all(|pair| pair[0] < pair[1]),
        "rows run top to bottom in {ORDER:?}, got y {ys:?}"
    );
}

#[test]
fn counts_ages_and_the_backends_rollout_state_are_the_rows() {
    let h = demo_staging();
    // ready is ready/desired: the mock's DEPLOYS, and for checkout-api, cart-worker and edge-proxy
    // the demo's pods (2, 1 and 1).
    for (ready, rows) in [("2/2", 1), ("1/1", 3), ("1/3", 1), ("0/1", 1)] {
        assert_eq!(
            h.get_all_by_label(ready).count(),
            rows,
            "{ready} ready pills"
        );
    }
    for age in ["118d", "90d", "240d", "8m", "300d", "55d"] {
        h.get_by_label(age);
    }
    // Four rollouts finished; the two the mock marks `bad` are stalled (ProgressDeadlineExceeded).
    assert_eq!(h.get_all_by_label("Complete").count(), 4);
    assert_eq!(h.get_all_by_label("Stalled").count(), 2);
}

#[test]
fn the_filter_keeps_rows_whose_name_or_namespace_matches() {
    let mut h = demo_staging();
    h.get_by_role(Role::TextInput).focus();
    h.run_steps(1);
    h.get_by_role(Role::TextInput).type_text("pay");
    h.run_steps(3);
    h.get_by_label("payments-gateway");
    assert!(h.query_by_label("checkout-api").is_none());
    assert!(h.query_by_label("edge-proxy").is_none());
    h.get_by_role(Role::TextInput).type_text("zzz");
    h.run_steps(3);
    h.get_by_label_contains("zzz");
    assert!(h.query_by_label("payments-gateway").is_none());
}

#[test]
fn a_forbidden_list_is_the_forbidden_state_and_never_a_table() {
    let forbidden = Step::Failed(
        QueryErrorKind::Forbidden,
        "deployments.apps is forbidden: the user cannot list resource \"deployments\"".to_owned(),
    );
    let h = open_deployments(lab(vec![forbidden]), egui::Key::Num1);
    h.get_by_label("You cannot list deployments here");
    assert!(h.query_by_label("Up to date").is_none());
}

#[test]
fn an_empty_live_list_says_so_and_a_partial_one_names_what_is_missing() {
    let h = open_deployments(
        lab(vec![Step::Rows(Vec::new(), ResultScope::Complete)]),
        egui::Key::Num1,
    );
    h.get_by_label_contains("No deployments in this cluster");

    let partial = ResultScope::Partial {
        missing: vec!["namespace secret-ns: forbidden".to_owned()],
    };
    let h = open_deployments(
        lab(vec![Step::Rows(vec![row("web-api")], partial)]),
        egui::Key::Num1,
    );
    h.get_by_label("web-api");
    h.get_by_label_contains("secret-ns");
}

#[test]
fn a_row_with_two_images_shows_the_first_and_how_many_more() {
    let h = open_deployments(
        lab(vec![Step::Rows(
            vec![row("web-api")],
            ResultScope::Complete,
        )]),
        egui::Key::Num1,
    );
    h.get_by_label("a:1");
    h.get_by_label("+1");
}

#[test]
fn the_restart_button_of_a_row_opens_the_confirmation_for_that_deployment() {
    let mut h = demo_staging();
    h.get_by_label("Restart payments-gateway").click();
    wait_until(&mut h, "the dialog", |h| {
        has_label(h, "Restart deployment?")
    });
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.get_by_label_contains(
        "Restarts deployment payments-gateway in payments on staging-eu: every pod is replaced",
    );
    h.get_by_label("Restart deployment");
}

#[test]
fn the_scale_button_of_a_row_opens_the_replicas_form_with_the_rows_count() {
    let mut h = demo_staging();
    h.get_by_label("Scale payments-gateway").click();
    wait_until(&mut h, "the form", |h| {
        has_label(h, "Currently 3 replicas.")
    });
    h.get_by_label("Scale deployment");
    // Nothing was asked of the server yet: there is no dry run on screen.
    assert!(h.query_by_label("Dry run: allowed.").is_none());
    h.run_steps(5);
    h.get_by_label("Next").click();
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    // The effect sentence pins the action, its count, the target and the context.
    h.get_by_label_contains(
        "Sets deployment payments-gateway in payments on staging-eu to 3 replicas",
    );
}

#[test]
fn enter_opens_the_detail_of_the_selected_row_and_escape_closes_it() {
    let mut h = demo_staging();
    h.get_by_label("cart-worker").click();
    h.run_steps(2);
    // Down once: checkout-api (same namespace, next name). Down again: edge-proxy.
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Deployment in ingress on");
    h.get_by_label("Close deployment");
    // provenance: derived from the owner's feedback ("a right pane should open in single click and
    // double click should expand that pane") and the mock's Esc rule (design/mock/NOTES.md, Object
    // side pane): Esc steps back one mode, expanded to pane to closed, so closing takes two presses.
    h.get_by_label("Scale");
    h.get_by_label("Restart");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Close deployment");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close deployment").is_none());
}

#[test]
fn the_detail_shows_the_backends_conditions_and_a_stalled_rollout_in_its_words() {
    let mut h = demo_staging();
    h.get_by_label("ledger-sync-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Deployment in ledger-sync on");
    h.get_by_label("Rollout stalled");
    // The fixture's own words for the Progressing condition, shown as given.
    assert!(
        h.get_all_by_label("ReplicaSet has timed out progressing.")
            .count()
            >= 1
    );
    // Since Wave 25 the whole object is read, and its conditions are a table: the reason and the
    // message are one cell.
    let reason = "ProgressDeadlineExceeded: ReplicaSet has timed out progressing.";
    wait_until(&mut h, "the conditions", |h| has_label(h, reason));
    h.get_by_label("Conditions");
}

#[test]
fn the_detail_buttons_open_the_same_confirmations() {
    let mut h = demo_staging();
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Restart").click();
    wait_until(&mut h, "the dialog", |h| {
        has_label(h, "Restart deployment?")
    });
    // The dialog grows over a few frames; click only once the button has settled.
    h.run_steps(5);
    h.get_by_label_contains("Cancel").click();
    wait_until(&mut h, "the dialog to close", |h| {
        !has_label(h, "Restart deployment?")
    });
    h.get_by_label("Scale").click();
    wait_until(&mut h, "the form", |h| {
        has_label(h, "Currently 3 replicas.")
    });
    h.run_steps(5);
    h.get_by_label("Next").click();
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.get_by_label_contains("Sets deployment payments-gateway in payments on staging-eu to 3");
}

#[test]
fn a_detail_whose_deployment_left_the_list_says_so_instead_of_showing_old_facts() {
    // The watch delivers two rows, then a list without the first once the detail is open: a gate,
    // not a pause, so a slow machine cannot drop the row before the test has opened it.
    let gate = Gate::new();
    let steps = vec![
        Step::Rows(
            vec![row("web-api"), row("web-worker")],
            ResultScope::Complete,
        ),
        Step::Until(gate.clone()),
        Step::Rows(vec![row("web-worker")], ResultScope::Complete),
        Step::Hang,
    ];
    let mut h = open_deployments(lab(steps), egui::Key::Num1);
    h.get_by_label("web-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Close deployment");
    gate.open();
    wait_until(&mut h, "the row to leave", |h| {
        has_label(h, "web-api is no longer listed")
    });
    // derived: the pane's own header (with its close button) stays to say so; what must go is the
    // old facts and the actions on them.
    h.get_by_label("Close deployment");
    assert!(h.query_by_label("Restart").is_none());
    assert!(h.query_by_label("Scale").is_none());
}

#[test]
fn the_keymap_drives_the_list_without_a_click_and_stays_quiet_in_the_filter() {
    // derived: wave-3 close-out item 3: Deployments keys come from the keymap scope, not from
    // egui focus, so no row needs a click first; and a focused text field keeps Down and Enter.
    let mut h = demo_staging();
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Close deployment");
    // derived: the mock's Esc rule: expanded to pane to closed (see the Enter test above).
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close deployment").is_none());
    h.key_press(egui::Key::Slash);
    h.run_steps(3);
    h.get_by_role(Role::TextInput).type_text("e");
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("Close deployment").is_none());
}
