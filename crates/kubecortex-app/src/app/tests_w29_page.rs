//! Wave 29 through the whole app: the Argo CD application page (the side pane and its expanded
//! form) over the demo fixtures. The header's actions, the Tree, Changes and Activity tabs, the
//! ticks of a selective sync and the Rollback gate.
//!
//! provenance: derived from the Wave 29 mock (design/mock/index.html, owner approved 2026-12-06) and
//! the fixture data in crates/kubecortex-api/src/fixture_backend/delivery_data.rs. The mock's
//! blocks used: `Wave 29 (2026-12-06)`, `PANE_DETAIL["argo-apps"]`, `w29Acts`, `w29ActivityTab`,
//! `w29ChangesTab` and `CONFIRMS["argo-*"]`. The expected values are worked out
//! by hand from that fixture: `checkout` (namespace argocd, staging-eu) has automated sync with
//! self-heal and no prune, last operation Succeeded, history ids 4 and 5 (5 newest, revision
//! 4c8a6e1), and resources `Deployment` shop/checkout-api (`OutOfSync`, Progressing), `Service`
//! shop/checkout-api (Synced, Healthy) and `ConfigMap` shop/old-flags (`OutOfSync`, requires pruning,
//! no health reported). The field-level diff is not stored by Argo CD, so it is Unsupported.
//! Object names are the fixture's and fictional (rule E7).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn app(key: egui::Key) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
            3600,
        ))),
        clock,
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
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
    crate::test_support::wait_still(h, text, |h| {
        h.query_all_by_label(text).next_back().map(|n| n.rect())
    });
    h.get_all_by_label(text)
        .next_back()
        .expect("the row")
        .click();
    h.run_steps(4);
}

/// Clicks the last widget whose label ends with `text` (a pane's action button).
fn press(h: &mut H, text: &str) {
    crate::test_support::wait_still(h, text, |h| {
        h.query_all_by_label_contains(text)
            .rfind(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.ends_with(text))
            })
            .map(|n| n.rect())
    });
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

/// Whether every widget labelled with `text` is disabled, and there is at least one.
fn all_disabled(h: &H, text: &str) -> bool {
    let mut nodes = h.query_all_by_label_contains(text).peekable();
    nodes.peek().is_some() && nodes.all(|n| n.accesskit_node().is_disabled())
}

/// Opens the `checkout` Application's side pane on the `GitOps` applications list.
fn checkout() -> H {
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| shown(h, "checkout"));
    row(&mut h, "checkout");
    wait_until(&mut h, "the pane", |h| shown(h, "Application in"));
    h
}

/// Clicks the page's tab or switch labelled exactly `text` (the last one, drawn in the pane).
fn tab(h: &mut H, text: &str) {
    // The pane's tab row can be drawn a frame after the pane, and slides in with it: wait until
    // the tab is there and still, or the click lands where it was (Windows CI, PR 88).
    crate::test_support::wait_still(h, text, |h| {
        h.query_all_by_label(text).next_back().map(|n| n.rect())
    });
    h.get_all_by_label(text)
        .next_back()
        .expect("the tab")
        .click();
    h.run_steps(4);
}

#[test]
fn terminate_is_disabled_while_nothing_runs() {
    // Derived: `checkout`'s last operation Succeeded, so no operation runs and Terminate is
    // disabled (mock `w29Acts`: `B("argo-terminate", ..., !running, ...)`).
    let h = checkout();
    assert!(
        all_disabled(&h, "Terminate"),
        "Terminate is disabled when nothing runs"
    );
}

#[test]
fn the_auto_sync_button_reads_suspend_and_its_dialog_says_so() {
    // Derived: `checkout` has an automated sync policy, so the button suspends it (mock
    // `w29Acts`: "Suspend auto-sync" when `auto`), and the dialog is titled for that verb.
    let mut h = checkout();
    press(&mut h, "Suspend auto-sync");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Suspend auto-sync"));
}

#[test]
fn hard_refresh_opens_its_own_dialog() {
    // Derived: the mock's header carries Refresh and Hard refresh on every Application
    // (`w29Acts`: `B("argo-hard-refresh", "broom", "Hard refresh", ...)`).
    let mut h = checkout();
    press(&mut h, "Hard refresh");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Hard refresh"));
}

#[test]
fn refresh_opens_the_refresh_dialog() {
    // Derived: as above, the plain refresh (`CONFIRMS["argo-refresh"]`).
    let mut h = checkout();
    press(&mut h, "Refresh");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Refresh"));
}

#[test]
fn activity_offers_no_rollback_while_auto_sync_is_on() {
    // Derived: Argo CD does not roll back while auto-sync is on (mock `w29ActivityTab`:
    // `rbDis`). Both history entries (4 and 5) are therefore disabled; 5 is also deployed now.
    let mut h = checkout();
    tab(&mut h, "Activity");
    wait_until(&mut h, "the history", |h| shown(h, "Deployed"));
    assert!(
        all_disabled(&h, "Rollback"),
        "no Rollback is offered while auto-sync is on"
    );
    assert!(
        shown(
            &h,
            "Argo CD does not roll back while auto-sync is on. Suspend auto-sync first."
        ),
        "the reason is said under the table"
    );
}

#[test]
fn the_declared_table_says_not_recorded_for_the_configmap() {
    // Derived: ConfigMap shop/old-flags reports no health, so the table says "not recorded"
    // (Wave 29 mock: no health value is ever invented for a declared object).
    let mut h = checkout();
    tab(&mut h, "Table");
    wait_until(&mut h, "the table", |h| shown(h, "old-flags"));
    // The health cell can land a frame after the name: wait for it rather than look once.
    wait_until(&mut h, "the ConfigMap's health", |h| {
        shown(h, "not recorded")
    });
}

#[test]
fn ticking_a_resource_and_syncing_it_opens_sync_resources() {
    // Derived: a ticked declared resource is synced on its own ("Sync 1 resource"), and the
    // dialog is titled for a selective sync (mock `CONFIRMS["argo-sync-sel"]`).
    let mut h = checkout();
    tab(&mut h, "Table");
    wait_until(&mut h, "the table", |h| shown(h, "old-flags"));
    h.get_by_label("Select Service checkout-api").click();
    h.run_steps(4);
    press(&mut h, "Sync 1 resource");
    wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Sync resources"));
}

#[test]
fn changes_say_the_field_differences_are_unsupported() {
    // Derived: Argo CD keeps no field-level difference in the Application's status (argo-cd
    // Application status), so the Changes tab says so with the engine's reason.
    let mut h = checkout();
    tab(&mut h, "Changes");
    wait_until(&mut h, "the changes", |h| shown(h, "old-flags"));
    assert!(
        shown(&h, "does not store field-level differences"),
        "the field diff is Unsupported, with the reason"
    );
}
