//! Wave 18, third pass: every operator screen, Helm and the Custom resources list wear their own
//! headers while loading, a refresh keeps their rows marked "Reading again", a context change
//! drops the kept rows, and the "N s" of a one-object read counts from when it was asked.
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)" and owner decisions 7 and 8 (`docs/plans/wave-18.md`), and rule A1 (rows read
//! from one context are never shown for another). The headers asserted are each screen's own
//! column set, the words the screen draws once it has rows. Objects are the demo fixture's,
//! fictional (rule E7). The injected `TestClock` stands in for time.

use super::tests::{TestClock, harness_sized, has_label, wait_until};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::HelmScenario;
use kubecortex_api::{
    DeliveryScenario, FixtureBackend, Gate, Scenario, Step, demo_delivery, mock_scaling_inputs,
};
use kubecortex_core::{
    ContextId, ContextInfo, NamespacePhase, NamespaceRow, ResultScope, ScalingInputs,
};
use std::sync::Arc;

type H = Harness<'static, super::App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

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

/// The demo staging delivery objects, each list waiting on `gate` before it answers (again on
/// every new watch).
fn gated_delivery(gate: &Gate) -> DeliveryScenario {
    let mut delivery = demo_delivery("staging-eu");
    for steps in delivery.objects.values_mut() {
        steps.insert(0, Step::Until(gate.clone()));
    }
    delivery
}

fn scenario(gate: &Gate) -> Scenario {
    let namespace = NamespaceRow {
        name: "checkout".to_owned(),
        phase: NamespacePhase::Active,
        created: None,
    };
    let inputs: ScalingInputs = mock_scaling_inputs();
    Scenario {
        namespaces: vec![
            Step::Rows(vec![namespace], ResultScope::Complete),
            Step::Hang,
        ],
        delivery: gated_delivery(gate),
        scaling: kubecortex_api::ScalingScenario {
            inputs: Some(inputs),
        },
        helm: HelmScenario::mock(),
        ..Scenario::default()
    }
}

/// Two contexts, `lab` (Alt+1) and `vault` (Alt+2); `gate` holds every list and snapshot.
fn backend(gate: &Gate) -> FixtureBackend {
    let backend = FixtureBackend::new(vec![
        (info("lab"), scenario(gate)),
        (info("vault"), scenario(gate)),
    ]);
    backend.hold_snapshots(Some(gate.clone()));
    backend
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn open(gate: &Gate) -> (H, Arc<TestClock>) {
    let (mut h, clock) = harness_sized(backend(gate), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the context to open", |h| {
        shown(h, "Live, watching")
    });
    (h, clock)
}

fn go(h: &mut H, screen: &str) {
    use egui_kittest::kittest::NodeT as _;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the palette's field")
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Opens `screen` while the gate is closed: nothing has answered, so the list is the skeleton.
fn loading(screen: &str) -> (H, Gate) {
    let gate = Gate::new();
    gate.open();
    let (mut h, _clock) = open(&gate);
    gate.close();
    go(&mut h, screen);
    h.run_steps(3);
    (h, gate)
}

// ---------------------------------------------------------------- headers while loading

fn headers_while_loading(screen: &str, region: &str, headers: &[&str], absent: &[&str]) {
    let (h, gate) = loading(screen);
    h.get_by_label(region);
    for header in headers {
        h.get_by_label(header);
    }
    for header in absent {
        assert!(
            h.query_by_label(header).is_none(),
            "{screen}: {header} is not one of its columns"
        );
    }
    gate.open();
}

#[test]
fn argo_cd_loads_under_its_own_headers() {
    headers_while_loading(
        "Argo CD applications",
        "Loading Argo CD applications from lab",
        // Wave 29: the GitOps list's columns (the mock's `w29ListApps`).
        &["Name", "Project", "Sync", "Health", "Source", "Activity"],
        &["Strategy", "Interval"],
    );
}

#[test]
fn flux_loads_under_its_own_headers() {
    headers_while_loading(
        "Flux resources",
        "Loading Flux resources from lab",
        &["Name", "Kind", "State", "Interval"],
        &["Strategy", "Health"],
    );
}

#[test]
fn rollouts_load_under_their_own_headers() {
    headers_while_loading(
        "Rollouts",
        "Loading rollouts from lab",
        &["Rollout", "Strategy", "Phase", "Step"],
        &["Health", "Interval"],
    );
}

#[test]
fn scaling_loads_under_its_own_headers() {
    headers_while_loading(
        "Scaling",
        "Loading scaling from lab",
        &["Workload", "Scalers", "Current", "Desired"],
        &["Health", "Interval"],
    );
}

#[test]
fn keda_loads_under_its_own_headers() {
    headers_while_loading(
        "KEDA scalers",
        "Loading KEDA scalers from lab",
        &["ScaledObject", "Triggers", "Replicas"],
        &["Health", "Interval"],
    );
}

#[test]
fn vertical_recommendations_load_under_their_own_headers() {
    headers_while_loading(
        "Vertical recommendations",
        "Loading vertical recommendations from lab",
        &["VPA", "Update mode", "Recommendation"],
        &["Health", "Interval"],
    );
}

#[test]
fn karpenter_loads_under_its_own_headers() {
    headers_while_loading(
        "Karpenter",
        "Loading Karpenter from lab",
        &["NodePool", "NodeClaims", "Limits against usage"],
        &["Health", "Interval"],
    );
}

#[test]
fn secret_sync_loads_under_its_own_headers() {
    headers_while_loading(
        "Secret sync",
        "Loading External Secrets from lab",
        &["ExternalSecret", "Store", "Last refresh"],
        &["Health", "Interval"],
    );
}

#[test]
fn helm_loads_under_its_own_headers() {
    headers_while_loading(
        "Helm releases",
        "Loading Helm releases from lab",
        &["Release", "Chart", "Revision", "Status"],
        &["Health", "Interval"],
    );
}

// ---------------------------------------------------------------- refresh keeps the rows

/// Waits until `screen` has its answer: no skeleton, and `row` (if any) drawn.
fn read(h: &mut H, screen: &str, ready: &str) {
    wait_until(h, screen, |h| shown(h, ready));
    h.run_steps(30);
}

/// F5 with the gate closed: the new read cannot answer, so the screen is "reading again".
fn refresh_held(h: &mut H, clock: &TestClock, gate: &Gate) {
    clock.advance(30);
    h.run_steps(2);
    gate.close();
    h.key_press(egui::Key::F5);
    h.run_steps(3);
}

fn keeps_rows_on_refresh(screen: &str, (row, ready): (&str, &str), noun: &str) {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(&gate);
    go(&mut h, screen);
    read(&mut h, screen, ready);
    refresh_held(&mut h, &clock, &gate);
    assert!(
        row.is_empty() || shown(&h, row),
        "{screen}: the rows stay on a refresh"
    );
    assert!(
        h.query_by_label_contains("Loading ").is_none(),
        "{screen}: no skeleton over rows already read"
    );
    let marks: Vec<String> = {
        use egui_kittest::kittest::NodeT as _;
        h.query_all_by_label_contains("Reading again")
            .filter_map(|n| {
                let node = n.accesskit_node();
                node.label().or_else(|| node.value())
            })
            .collect()
    };
    assert!(
        marks
            .iter()
            .any(|m| m.contains(&format!("\u{b7} {noun} as read at "))),
        "{screen}: {marks:?}"
    );
    // A refresh while the first is still out keeps them too.
    h.key_press(egui::Key::F5);
    h.run_steps(3);
    assert!(
        row.is_empty() || shown(&h, row),
        "{screen}: the rows stay after a second F5"
    );
    gate.open();
    wait_until(&mut h, "the new answer", |h| {
        h.query_by_label_contains("Reading again").is_none()
    });
    assert!(
        row.is_empty() || shown(&h, row),
        "{screen}: the new answer still has the row"
    );
}

/// The rows of `lab` are never shown for `vault` (rule A1).
fn drops_rows_on_a_context_change(screen: &str, (row, ready): (&str, &str), region: &str) {
    let gate = Gate::new();
    gate.open();
    let (mut h, clock) = open(&gate);
    go(&mut h, screen);
    read(&mut h, screen, ready);
    refresh_held(&mut h, &clock, &gate);
    h.get_by_label_contains("Reading again");
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    h.run_steps(6);
    // Wave 21 X3: a context opened for the first time shows its Overview; the same screen there
    // is a tab of its own.
    go(&mut h, screen);
    h.run_steps(6);
    assert!(
        h.query_by_label_contains("Reading again").is_none(),
        "{screen}: vault is not reading lab's rows again"
    );
    assert!(
        row.is_empty() || !shown(&h, row),
        "{screen}: lab's rows are not shown in vault"
    );
    h.get_by_label_contains(region);
    gate.open();
}

// Wave 30 (own commit): the GitOps list's freshness line names Argo CD and Flux objects apart,
// as the approved Wave 29 mock's header does (`SCREENS["argo-apps"]`: "${ARGO.length} Argo CD
// and ${FLUX.length} Flux objects", ARGO counting ApplicationSets). derived by hand from
// `demo_delivery("staging-eu")`: 7 Applications + 1 ApplicationSet (team-apps) = 8 Argo CD
// objects; 5 Kustomizations + 2 HelmReleases = 7 Flux objects. While a refresh is held, the
// Applications and Flux rows are kept but the ApplicationSets' watch restarts with nothing kept
// (`Wave29::refresh`), so the list holds 7 Argo CD objects then.
#[test]
fn a_refresh_of_argo_cd_keeps_the_applications_and_marks_them() {
    keeps_rows_on_refresh(
        "Argo CD applications",
        ("legacy-api", "Live, watching 8 Argo CD and 7 Flux objects"),
        "7 Argo CD and 7 Flux objects",
    );
}

#[test]
fn a_refresh_of_karpenter_keeps_the_pools_and_marks_them() {
    keeps_rows_on_refresh("Karpenter", ("burst-q9w4z", "Snapshot taken"), "Karpenter");
}

#[test]
fn a_refresh_of_secret_sync_keeps_the_rows_and_marks_them() {
    keeps_rows_on_refresh("Secret sync", ("", "Snapshot taken"), "External Secrets");
}

#[test]
fn a_refresh_of_helm_keeps_the_releases_and_marks_them() {
    keeps_rows_on_refresh(
        "Helm releases",
        ("edge-proxy", "Snapshot taken"),
        "4 releases",
    );
}

#[test]
fn argo_cd_rows_do_not_cross_a_context_change() {
    drops_rows_on_a_context_change(
        "Argo CD applications",
        ("legacy-api", "Live, watching 8 Argo CD and 7 Flux objects"),
        "Loading Argo CD",
    );
}

#[test]
fn karpenter_rows_do_not_cross_a_context_change() {
    drops_rows_on_a_context_change(
        "Karpenter",
        ("burst-q9w4z", "Snapshot taken"),
        "Loading Karpenter",
    );
}

#[test]
fn helm_rows_do_not_cross_a_context_change() {
    drops_rows_on_a_context_change(
        "Helm releases",
        ("edge-proxy", "Snapshot taken"),
        "Loading Helm",
    );
}

// ---------------------------------------------------------------- "N s" counts from the ask

/// Staging-eu open over the demo fixtures, with the one-object reads held on a closed gate.
fn staging_held() -> (H, Arc<TestClock>, Gate) {
    let gate = Gate::new();
    let backend = FixtureBackend::demo();
    backend.hold_snapshots(Some(gate.clone()));
    let (mut h, clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    (h, clock, gate)
}

#[test]
fn the_yaml_label_counts_from_when_the_object_was_asked_for() {
    let (mut h, clock, gate) = staging_held();
    h.get_all_by_label("Deployments")
        .next()
        .expect("a sidebar entry")
        .click();
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    // Under two seconds the line is reserved but has no words.
    assert!(h.query_by_label_contains("Reading the object").is_none());
    clock.advance(5);
    h.run_steps(3);
    h.get_by_label_contains("Reading the object from staging-eu\u{2026} 5 s");
    gate.open();
}

#[test]
fn the_detail_label_counts_from_when_the_row_was_asked_for() {
    let (mut h, clock, gate) = staging_held();
    go(&mut h, "Services");
    wait_until(&mut h, "the services", |h| {
        shown(h, "Live, watching") && shown(h, "checkout-api")
    });
    h.get_by_label("checkout-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label_contains("Reading the details").is_none());
    clock.advance(5);
    h.run_steps(3);
    h.get_by_label_contains("Reading the details from staging-eu\u{2026} 5 s");
    gate.open();
}
