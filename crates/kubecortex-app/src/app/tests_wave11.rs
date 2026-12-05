//! The Wave 10/11 operator screens driven through the whole app over the demo fixtures: the
//! Delivery and Scaling lists open their side pane on a click, an action opens the operator
//! confirmation (its prepare goes through the Api), a protected context shows the production
//! banner and the gate's reason instead of the action (A11), and a tool that is not installed is
//! drawn as that state.
//! provenance: derived from the mock (`design/mock/index.html`: `SCREENS.argo`, `SCREENS.scaling`,
//! `SCREENS.esync`, `PANE_DETAIL`, `notInstalled`, `CONFIRMS["argo-sync"]`) and the parallel
//! build plan's W11 screens brief (A11: production is PR-only, the reason is shown). Object names
//! are the fixture's (`kubecortex-api` demo, `scaling_data.rs`, `esync_demo.rs`), fictional (rule E7).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn app(key: egui::Key, protected: bool) -> H {
    let clock = Arc::new(TestClock::default());
    let mut app = App::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
            3600,
        ))),
        clock,
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([kubecortex_core::ContextId("staging-eu".to_owned())]);
    }
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the context", |h| has_label(h, "Live, watching"));
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens `screen` through the Go to palette (the sidebar is taller than the window).
fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Clicks the last widget labelled exactly `text` (a list row, drawn under any attention panel).
fn row(h: &mut H, text: &str) {
    h.get_all_by_label(text)
        .next_back()
        .expect("the row")
        .click();
    h.run_steps(4);
}

/// Clicks the last widget whose label ends with `text` (a pane's action button).
fn press(h: &mut H, text: &str) {
    h.query_all_by_label_contains(text)
        .rfind(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(text))
        })
        .expect("the button")
        .click();
    h.run_steps(4);
}

#[test]
fn an_argo_application_opens_its_pane_and_sync_opens_the_confirmation() {
    let mut h = app(egui::Key::Num2, false);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| shown(h, "checkout"));
    row(&mut h, "checkout");
    wait_until(&mut h, "the pane", |h| shown(h, "Application in"));
    press(&mut h, " Sync");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Sync application"));
}

#[test]
fn a_protected_context_shows_the_banner_and_the_gates_reason_instead_of_resume() {
    let mut h = app(egui::Key::Num2, true);
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the ScaledObjects", |h| shown(h, "orders-worker"));
    assert!(shown(&h, "staging-eu is production"), "the A11 banner");
    row(&mut h, "orders-worker");
    wait_until(&mut h, "the pane", |h| shown(h, "ScaledObject in checkout"));
    // `ScaledObjectPause` is a pull request that cannot be drafted yet: Unsupported, with the
    // gate's words (kubecortex-api `production::verdict`).
    assert!(
        shown(
            &h,
            "is production, which is changed only through a pull request (A11)"
        ),
        "the gate's words are shown under the action"
    );
    press(&mut h, " Resume");
    assert_eq!(h.state().ops_dialog(), None, "a gated action opens nothing");
}

#[test]
fn argo_sync_stays_offered_on_a_protected_context() {
    // A11 keeps a sync to Git confirmed as usual on production (`ChangeKind::ArgoSync` is
    // `Allowed`).
    let mut h = app(egui::Key::Num2, true);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| shown(h, "checkout"));
    row(&mut h, "checkout");
    wait_until(&mut h, "the pane", |h| shown(h, "Application in"));
    press(&mut h, " Sync");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Sync application"));
}

#[test]
fn the_scaling_home_lists_attention_and_a_workload_opens_its_chain() {
    let mut h = app(egui::Key::Num2, false);
    go(&mut h, "Scaling");
    wait_until(&mut h, "the scaling home", |h| {
        shown(h, "Workloads and their scalers")
    });
    assert!(
        shown(&h, "NodePool general"),
        "the pool at its limit needs attention"
    );
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the ScaledObjects", |h| shown(h, "orders-worker"));
    row(&mut h, "orders-worker");
    wait_until(&mut h, "the pane", |h| shown(h, "ScaledObject in checkout"));
    press(&mut h, " Resume");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(
        h.state().ops_dialog().as_deref(),
        Some("Resume ScaledObject")
    );
}

#[test]
fn secret_sync_on_a_cluster_without_it_says_not_installed() {
    let mut h = app(egui::Key::Num1, false);
    go(&mut h, "Secret sync");
    wait_until(&mut h, "the state", |h| {
        shown(h, "External Secrets is not installed on this cluster")
    });
}

#[test]
fn an_external_secret_opens_its_trace_and_force_refresh_confirms() {
    let mut h = app(egui::Key::Num2, false);
    go(&mut h, "Secret sync");
    wait_until(&mut h, "the ExternalSecrets", |h| shown(h, "db-creds"));
    row(&mut h, "db-creds");
    wait_until(&mut h, "the trace", |h| {
        shown(h, "Linked by spec.secretStoreRef")
    });
    press(&mut h, " Force refresh");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Force refresh"));
}
