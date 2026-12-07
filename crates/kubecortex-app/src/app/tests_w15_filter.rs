//! Wave 15: the list filter on the Argo CD applications and Flux resources screens, driven
//! through the whole app over the demo fixtures (rule E4: no network, no wall clock). All names are
//! the fixture's, fictional (rule E7). The Secrets and Helm filters are tested beside their
//! screens (`screens/secrets/tests_filter.rs`, `screens/helm/tests_filter.rs`).
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html` at
//! 15fb0ad: `SCREENS["argo-apps"]`, `SCREENS.flux`, `lfAny`, `lfField`, `noMatch(noun, total,
//! false)` and the capture keydown handler's `ArrowDown`/`Enter` branch; `design/mock/NOTES.md`,
//! "List filter on Argo CD, Flux, Secrets and Helm (Wave 15)"; shots in
//! `design/mock-shots-w15/`). Counts are hand-derived from the demo's `staging-eu` delivery
//! objects (`kubecortex-api` `fixture_backend/delivery.rs` and `delivery_data.rs`): 7 Applications
//! in `argocd` (catalog, checkout, search, batch-jobs, legacy-api, mystery, preview-7), all in
//! project `default`, only `checkout` with a destination namespace (`shop`), `preview-7`
//! reporting the unknown health `Hibernating`; 7 Flux resources in `flux-system`, five
//! Kustomizations (apps, infra, nightly, fresh, syncing) and two `HelmReleases` (ingress,
//! legacy-chart).

use super::tests::{harness_over, harness_sized, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::{DeliveryScenario, FixtureBackend, Scenario};
use kubecortex_core::{
    Access, ContextInfo, CrdSeen, OperatorFamily, OperatorPresence, OperatorStatus,
};
use std::time::Duration;

type H = Harness<'static, App>;

// Wave 29: the GitOps list holds 15 rows under its tiles and health bar, and the table draws
// only the rows in view, so the window is tall enough for every row.
const WIDE: egui::Vec2 = egui::vec2(1440.0, 1500.0);

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens the demo context on Alt+`key`.
fn demo(key: egui::Key) -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the context", |h| has_label(h, "Live, watching"));
    h
}

/// Opens `screen` through the Go to palette (the sidebar is taller than the window).
fn go(h: &mut H, screen: &str) {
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

/// Presses `/` and types `text` into the list filter.
fn filter(h: &mut H, label: &str, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    h.get_by_label(label).type_text(text);
    h.run_steps(3);
}

fn placeholder(h: &H, label: &str) -> Option<String> {
    h.get_by_label(label)
        .accesskit_node()
        .placeholder()
        .map(str::to_owned)
}

/// staging-eu's Argo CD applications, all 7 listed.
fn argo() -> H {
    let mut h = demo(egui::Key::Num2);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| {
        has_label(h, "Filter applications") && shown(h, "preview-7")
    });
    h
}

/// staging-eu's Flux resources, all 7 listed.
fn flux() -> H {
    let mut h = demo(egui::Key::Num2);
    go(&mut h, "Flux resources");
    wait_until(&mut h, "the Flux resources", |h| {
        has_label(h, "Filter Flux resources") && shown(h, "legacy-chart")
    });
    h
}

#[test]
fn argo_placeholder_names_the_matched_fields() {
    let h = argo();
    assert_eq!(
        placeholder(&h, "Filter applications").as_deref(),
        Some("Filter by name, project, namespace or kind")
    );
}

#[test]
fn argo_matches_the_name() {
    let mut h = argo();
    filter(&mut h, "Filter applications", "check");
    // Wave 29: the list holds 15 objects (7 Applications, 1 ApplicationSet, 5 Kustomizations,
    // 2 HelmReleases; the mock's `w29Items`); only checkout says "check".
    h.get_by_label("1 of 15");
    // Wave 20: the text also names the namespace `checkout`, which the list offers; the row too.
    assert!(h.query_all_by_label("checkout").count() >= 1);
    assert!(!shown(&h, "catalog"));
}

#[test]
fn argo_matches_the_destination_namespace() {
    // Only checkout deploys to `shop`; its name does not say so.
    let mut h = argo();
    filter(&mut h, "Filter applications", "shop");
    // Wave 29: of the 15 objects only checkout deploys to `shop`; Flux objects have no
    // destination namespace.
    h.get_by_label("1 of 15");
    h.get_by_label("checkout");
    assert!(!shown(&h, "batch-jobs"));
}

#[test]
fn argo_matches_the_project() {
    // Every demo application is in project `default`; no name, and no destination namespace,
    // says "default".
    let mut h = argo();
    filter(&mut h, "Filter applications", "default");
    // Wave 29: the 7 Applications plus the ApplicationSet team-apps, whose template names
    // project `default` (delivery_data.rs); the Flux objects have no project.
    h.get_by_label("8 of 15");
    h.get_by_label("preview-7");
}

#[test]
fn argo_never_matches_the_applications_own_namespace_or_its_health() {
    // Every Application lives in argocd, so its own namespace would match all rows (NOTES.md);
    // health is not a matched field.
    let mut h = argo();
    filter(&mut h, "Filter applications", "argocd");
    h.get_by_label_contains("No applications match \u{201c}argocd\u{201d}");
    // The field's clear button (the card has one too).
    h.get_all_by_label("Clear filter")
        .next()
        .expect("the field's button")
        .click();
    h.run_steps(3);
    filter(&mut h, "Filter applications", "healthy");
    h.get_by_label_contains("No applications match \u{201c}healthy\u{201d}");
}

#[test]
fn argo_no_match_says_so_with_the_total_and_keeps_the_unknown_notice() {
    let mut h = argo();
    filter(&mut h, "Filter applications", "zz-nothing");
    h.get_by_label_contains("No applications match \u{201c}zz-nothing\u{201d}");
    // Wave 29: the list holds 15 objects.
    h.get_by_label_contains("The list has 15 applications");
    h.get_by_label_contains("This is the filter, not an empty cluster.");
    // preview-7 is hidden, its unknown health is still named above the list. Wave 30: the
    // mock's one muted line (`w29ListApps`: "<name> reports health <value>, which this version
    // doesn't know. Shown as reported, never as healthy."), replacing the amber box's title.
    assert!(shown(
        &h,
        "preview-7 reports health Hibernating, which this version doesn't know"
    ));
    assert_eq!(h.get_all_by_label("Clear filter").count(), 2);
    h.get_all_by_label("Clear filter")
        .last()
        .expect("the card's button")
        .click();
    h.run_steps(3);
    h.get_by_label("catalog");
}

#[test]
fn argo_down_from_the_field_moves_into_the_rows_and_opens_the_first() {
    let mut h = argo();
    filter(&mut h, "Filter applications", "check");
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(4);
    assert!(!h.ctx.text_edit_focused(), "the field let go");
    wait_until(&mut h, "the pane", |h| shown(h, "Application in argocd"));
    h.get_by_label("Close details");
}

#[test]
fn argo_forbidden_has_no_filter() {
    // prod-payments (Alt+3): the Application CRD is served but not listable.
    let mut h = demo(egui::Key::Num3);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the refusal", |h| {
        shown(h, "Argo CD cannot be listed")
    });
    assert!(h.query_by_label("Filter applications").is_none());
}

#[test]
fn flux_placeholder_names_the_matched_fields() {
    let h = flux();
    assert_eq!(
        placeholder(&h, "Filter Flux resources").as_deref(),
        Some("Filter by name, kind or namespace")
    );
}

#[test]
fn flux_matches_the_kind() {
    let mut h = flux();
    filter(&mut h, "Filter Flux resources", "helmrelease");
    h.get_by_label("2 of 7");
    h.get_by_label("ingress");
    h.get_by_label("legacy-chart");
    assert!(!shown(&h, "nightly"));
}

#[test]
fn flux_matches_the_name() {
    let mut h = flux();
    filter(&mut h, "Filter Flux resources", "infra");
    h.get_by_label("1 of 7");
    assert!(!shown(&h, "syncing"));
}

#[test]
fn flux_matches_the_namespace_while_the_list_spans_namespaces() {
    let mut h = flux();
    filter(&mut h, "Filter Flux resources", "flux-system");
    h.get_by_label("7 of 7");
}

#[test]
fn flux_no_match_says_so_with_the_total() {
    let mut h = flux();
    filter(&mut h, "Filter Flux resources", "zz-nothing");
    h.get_by_label_contains("No Flux resources match \u{201c}zz-nothing\u{201d}");
    h.get_by_label_contains("The list has 7 Flux resources");
    assert!(!shown(&h, "legacy-chart"));
}

#[test]
fn flux_enter_from_the_field_opens_the_first_row_shown() {
    let mut h = flux();
    filter(&mut h, "Filter Flux resources", "nightly");
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(!h.ctx.text_edit_focused(), "the field let go");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close details"));
}

/// One context named `lab` whose Flux is in the state `seen`.
fn flux_gate(seen: CrdSeen) -> FixtureBackend {
    let info = ContextInfo {
        id: kubecortex_core::ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let scenario = Scenario {
        delivery: DeliveryScenario {
            presence: Some(vec![OperatorStatus {
                family: OperatorFamily::Flux,
                presence: OperatorPresence::judge(OperatorFamily::Flux, seen),
            }]),
            ..DeliveryScenario::default()
        },
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

fn flux_over(backend: FixtureBackend, title: &str) -> H {
    let clock = Arc::new(super::tests::TestClock::default());
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(3);
    go(&mut h, "Flux resources");
    wait_until(&mut h, title, |h| shown(h, title));
    h
}

#[test]
fn flux_not_installed_has_no_filter() {
    let h = flux_over(
        flux_gate(CrdSeen::Absent),
        "Flux is not installed on this cluster",
    );
    assert!(h.query_by_label("Filter Flux resources").is_none());
}

#[test]
fn flux_forbidden_has_no_filter() {
    let seen = CrdSeen::Present {
        served: OperatorFamily::Flux
            .known_versions()
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
        access: Access::Forbidden,
    };
    let h = flux_over(flux_gate(seen), "Flux cannot be listed");
    assert!(h.query_by_label("Filter Flux resources").is_none());
}
