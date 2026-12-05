//! Wave 18, second pass: a refresh keeps the rows of every list (owner decision 8), and every
//! list's skeleton shows that list's own headers (owner decision 7, `docs/plans/wave-18.md`).
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)" and owner decisions 7 and 8; the headers asserted are the ones each screen's own
//! column set draws, picked because the generic Name, Status, Age set lacks them. Rows are
//! fictional (rule E7). The injected `TestClock` stands in for time.

use super::kinds::rig::{H, WIDE, go, shown};
use crate::app::tests::{TestClock, harness_sized, has_label, wait_until};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, Gate, Scenario, Step, fixture_epoch};
use kubecortex_core::{
    Cell, ContextId, ContextInfo, KindRow, NamespacePhase, NamespaceRow, ResourceKind, ResultScope,
    SecretKey, SecretRow,
};
use std::sync::Arc;
use std::time::Duration;

fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/lab.yaml".into(),
        is_current: false,
    }
}

/// A script that waits on `gate` before it answers, again on every new watch.
fn gated<T>(gate: &Gate, rows: Vec<T>) -> Vec<Step<T>> {
    vec![
        Step::Until(gate.clone()),
        Step::Rows(rows, ResultScope::Complete),
    ]
}

fn namespace(name: &str) -> NamespaceRow {
    NamespaceRow {
        name: name.to_owned(),
        phase: NamespacePhase::Active,
        created: fixture_epoch().checked_sub(Duration::from_hours(48)),
    }
}

fn secret(name: &str) -> SecretRow {
    SecretRow {
        name: name.to_owned(),
        namespace: "web".to_owned(),
        type_: "Opaque".to_owned(),
        keys: vec![SecretKey {
            name: "token".to_owned(),
            bytes: 12,
        }],
        created: fixture_epoch().checked_sub(Duration::from_hours(24)),
    }
}

fn config_map(name: &str) -> KindRow {
    KindRow {
        kind: Some(ResourceKind::ConfigMap),
        name: name.to_owned(),
        namespace: Some("web".to_owned()),
        created: None,
        cells: vec![
            Cell::Text(name.to_owned()),
            Cell::Text("web".to_owned()),
            Cell::Number(3),
            Cell::None,
        ],
    }
}

/// Two contexts, `lab` (Alt+1) and `vault` (Alt+2), whose lists all wait on `gate`.
fn backend(gate: &Gate) -> FixtureBackend {
    let scenario = |tag: &str| Scenario {
        namespaces: gated(gate, vec![namespace("web")]),
        secrets: gated(gate, vec![secret(&format!("{tag}-db"))]),
        kinds: [(
            ResourceKind::ConfigMap,
            gated(gate, vec![config_map(&format!("{tag}-settings"))]),
        )]
        .into(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![
        (info("lab"), scenario("lab")),
        (info("vault"), scenario("vault")),
    ])
}

fn open(backend: FixtureBackend) -> (H, Arc<TestClock>) {
    let (mut h, clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the context to open", |h| has_label(h, "Secrets"));
    (h, clock)
}

fn see(h: &mut H, text: &str) {
    wait_until(h, text, |h| shown(h, text));
}

/// F5 with the gate closed: the new read cannot answer, so the screen is "reading again".
fn refresh_held(h: &mut H, clock: &TestClock, gate: &Gate) {
    clock.advance(30);
    h.run_steps(2);
    gate.close();
    h.key_press(egui::Key::F5);
    h.run_steps(3);
}

#[test]
fn a_refresh_of_secrets_keeps_the_rows_and_marks_them() {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(backend(&gate));
    go(&mut h, "Secrets");
    see(&mut h, "lab-db");
    refresh_held(&mut h, &clock, &gate);
    assert!(shown(&h, "lab-db"), "the rows stay");
    assert!(h.query_by_label_contains("Loading secrets").is_none());
    h.get_by_label_contains("Reading again \u{b7} 1 secret as read at ");
    gate.open();
    wait_until(&mut h, "the new answer", |h| {
        h.query_by_label_contains("Reading again").is_none()
    });
    assert!(shown(&h, "lab-db"));
}

#[test]
fn a_refresh_of_a_generic_list_keeps_the_rows_and_marks_them() {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(backend(&gate));
    go(&mut h, "ConfigMaps");
    see(&mut h, "lab-settings");
    refresh_held(&mut h, &clock, &gate);
    assert!(shown(&h, "lab-settings"), "the rows stay");
    assert!(h.query_by_label_contains("Loading configmaps").is_none());
    h.get_by_label_contains("Reading again \u{b7} 1 configmap as read at ");
    gate.open();
    wait_until(&mut h, "the new answer", |h| {
        h.query_by_label_contains("Reading again").is_none()
    });
}

#[test]
fn a_refresh_of_namespaces_keeps_the_rows_and_marks_them() {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(backend(&gate));
    go(&mut h, "Namespaces");
    see(&mut h, "Live, watching 1 namespace");
    refresh_held(&mut h, &clock, &gate);
    assert!(h.query_by_label_contains("Loading namespaces").is_none());
    h.get_by_label_contains("Reading again \u{b7} 1 namespace as read at ");
    gate.open();
}

#[test]
fn a_second_refresh_before_the_first_answered_keeps_the_rows() {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(backend(&gate));
    go(&mut h, "Secrets");
    see(&mut h, "lab-db");
    refresh_held(&mut h, &clock, &gate);
    h.get_by_label_contains("Reading again");
    // The first read has not answered; asking again must not throw the rows away.
    h.key_press(egui::Key::F5);
    h.run_steps(3);
    assert!(shown(&h, "lab-db"), "the rows stay after a second refresh");
    h.get_by_label_contains("Reading again \u{b7} 1 secret as read at ");
    gate.open();
}

#[test]
fn rows_kept_for_one_context_are_never_shown_for_another() {
    // Rule A1: the rows of `lab` were read from `lab`. Switching to `vault` while the refresh
    // is out must show `vault` loading, never `lab`'s rows under it.
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(backend(&gate));
    go(&mut h, "Secrets");
    see(&mut h, "lab-db");
    refresh_held(&mut h, &clock, &gate);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    h.run_steps(5);
    // Wave 21 X3: `vault` opens on its Overview; its Secrets are a tab of their own.
    go(&mut h, "Secrets");
    h.run_steps(5);
    assert!(!shown(&h, "lab-db"), "lab's rows are not shown in vault");
    assert!(h.query_by_label_contains("Reading again").is_none());
    h.get_by_label("Loading secrets from vault");
    gate.open();
}

#[test]
fn a_loading_list_shows_its_own_headers_not_the_generic_three() {
    // Headers the generic Name, Status, Age set lacks: Secrets has Type and Keys, a generic
    // list has its own (ConfigMaps: Keys), Problems has Severity and Why.
    let gate = Gate::new();
    let (mut h, _clock) = open(backend(&gate));
    go(&mut h, "Secrets");
    h.run_steps(2);
    h.get_by_label("Loading secrets from lab");
    for header in ["Name", "Namespace", "Type", "Keys", "Age"] {
        h.get_by_label(header);
    }
    assert!(h.query_by_label("Status").is_none(), "no invented header");
    go(&mut h, "ConfigMaps");
    h.run_steps(2);
    h.get_by_label("Loading configmaps from lab");
    h.get_by_label("Keys");
    assert!(h.query_by_label("Status").is_none(), "no invented header");
    go(&mut h, "Problems, count not read yet");
    h.run_steps(2);
    h.get_by_label("Loading problems from lab");
    for header in ["Severity", "Kind", "Object", "Why", "Since", "Evidence"] {
        h.get_by_label(header);
    }
    gate.open();
}
