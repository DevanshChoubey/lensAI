//! Wave 17: `↑`/`↓` and `Enter` on the Wave 14 lists that lacked them, driven through the whole
//! app over the demo fixtures (rule E4: no network, no wall clock). Pods, Deployments, Nodes and the
//! generic lists have their own key tests; this covers Namespaces and Rollouts. All names are the
//! fixture's, fictional (rule E7).
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html` at
//! W17: `moveSel`, the capture keydown handler's `ArrowDown`/`ArrowUp`/`Enter` branches,
//! `SCREENS.namespaces` rows with `data-nsrow`, `KEYS.namespaces` and `KEYS.rollout`; shots
//! `design/mock-shots-w17/k01-namespaces-row-keys.png` and `k02-rollouts-row-keys.png`;
//! `design/mock/NOTES.md`, "Wave 17"): the arrows move a selection over the rows as shown and stop
//! at the first and the last; with nothing selected `↓` picks the first; on Namespaces, which has no
//! pane, `Enter` scopes to the selected namespace (what a click does) and the arrows never change
//! the scope; on Rollouts the pane follows the selection and `Enter` expands it. The keys do not
//! fire while the filter field has the keyboard: the task's constraint for Wave 17 ("not beyond what
//! the main lists already do"; the W14 lists keep the field's keys to the field), which differs from
//! the mock's field handler (NOTES, "Wave 17", open difference). Rows are hand-derived from the demo's `staging-eu` (`kubecortex-api`
//! `fixture_backend/demo.rs`, `staging_namespaces`: checkout, ingress, kube-system, ledger-sync,
//! monitoring, payments, sorted by name; `fixture_backend/delivery.rs`, `rollouts`: one Rollout,
//! shop/checkout-api).

use super::tests::{harness_sized, has_label, wait_until};
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, super::App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Opens `staging-eu` (Alt+2) and waits for its watch.
fn staging() -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the context", |h| has_label(h, "Live, watching"));
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn key(h: &mut H, key: egui::Key) {
    h.key_press(key);
    h.run_steps(3);
}

/// Opens `screen` through the Go to palette.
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

fn namespaces() -> H {
    let mut h = staging();
    h.get_all_by_label("Namespaces")
        .next()
        .expect("the sidebar entry")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the namespaces", |h| {
        has_label(h, "Filter namespaces") && shown(h, "ledger-sync")
    });
    h
}

fn scope_is(h: &H, label: &str) -> bool {
    h.query_by_label(&format!("Namespace scope: {label}"))
        .is_some()
}

#[test]
fn namespaces_arrows_move_the_selection_and_enter_scopes_to_it() {
    let mut h = namespaces();
    key(&mut h, egui::Key::ArrowDown); // checkout, the first
    key(&mut h, egui::Key::ArrowDown); // ingress
    key(&mut h, egui::Key::ArrowDown); // kube-system
    key(&mut h, egui::Key::ArrowUp); // ingress
    assert!(
        scope_is(&h, "All namespaces"),
        "the arrows move the selection, never the scope"
    );
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the scope", |h| scope_is(h, "ingress"));
}

#[test]
fn namespaces_arrows_stop_at_the_first_and_the_last_row() {
    let mut h = namespaces();
    key(&mut h, egui::Key::ArrowUp); // nothing selected: the first
    key(&mut h, egui::Key::ArrowUp); // stays on the first
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the scope", |h| scope_is(h, "checkout"));
    for _ in 0..8 {
        key(&mut h, egui::Key::ArrowDown);
    }
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the scope", |h| scope_is(h, "payments"));
}

#[test]
fn namespaces_arrows_move_over_the_rows_the_filter_shows() {
    let mut h = namespaces();
    key(&mut h, egui::Key::Slash);
    h.get_by_label("Filter namespaces").type_text("ing");
    h.run_steps(3);
    h.get_by_label("2 of 6"); // ingress, monitoring
    // Leave the field by clicking elsewhere: the Status title (every phase is Active, and the
    // tie-break is the name, so the order stays).
    h.get_by_label("Status").click();
    h.run_steps(3);
    assert!(
        !h.get_by_label("Filter namespaces")
            .accesskit_node()
            .is_focused()
    );
    key(&mut h, egui::Key::ArrowDown); // ingress
    key(&mut h, egui::Key::ArrowDown); // monitoring
    key(&mut h, egui::Key::ArrowDown); // stays on monitoring, the last shown
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the scope", |h| scope_is(h, "monitoring"));
}

#[test]
fn namespaces_keys_do_not_fire_while_the_filter_has_the_keyboard() {
    let mut h = namespaces();
    key(&mut h, egui::Key::Slash);
    assert!(
        h.get_by_label("Filter namespaces")
            .accesskit_node()
            .is_focused()
    );
    key(&mut h, egui::Key::ArrowDown);
    key(&mut h, egui::Key::Enter);
    assert!(
        scope_is(&h, "All namespaces"),
        "Enter in the field scopes nothing"
    );
    // Esc on the empty field leaves it; nothing was selected, so Enter does nothing.
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Enter);
    assert!(
        scope_is(&h, "All namespaces"),
        "the field's ↓ selected no row"
    );
    key(&mut h, egui::Key::ArrowDown);
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the scope", |h| scope_is(h, "checkout"));
}

#[test]
fn namespaces_hint_bar_shows_the_list_keys() {
    let h = namespaces();
    h.get_by_label("↑ ↓: Rows");
    h.get_by_label("Enter: Scope to it");
    h.get_by_label("/: Filter");
}

fn rollouts() -> H {
    let mut h = staging();
    go(&mut h, "Rollouts");
    wait_until(&mut h, "the rollouts", |h| {
        has_label(h, "Filter rollouts") && shown(h, "checkout-api")
    });
    h
}

#[test]
fn rollouts_down_opens_the_first_row_in_the_pane_and_enter_expands_it() {
    let mut h = rollouts();
    assert!(h.query_by_label("Expand").is_none(), "no pane yet");
    key(&mut h, egui::Key::ArrowDown);
    wait_until(&mut h, "the pane", |h| h.query_by_label("Expand").is_some());
    // One row: Up and Down stay on it.
    key(&mut h, egui::Key::ArrowUp);
    key(&mut h, egui::Key::ArrowDown);
    assert!(h.query_by_label("Expand").is_some());
    key(&mut h, egui::Key::Enter);
    wait_until(&mut h, "the full page", |h| {
        h.query_by_label("Collapse").is_some()
    });
}

#[test]
fn rollouts_keys_do_not_fire_while_the_filter_has_the_keyboard() {
    let mut h = rollouts();
    key(&mut h, egui::Key::Slash);
    assert!(
        h.get_by_label("Filter rollouts")
            .accesskit_node()
            .is_focused()
    );
    key(&mut h, egui::Key::ArrowDown);
    key(&mut h, egui::Key::Enter);
    assert!(h.query_by_label("Expand").is_none(), "no pane opened");
    assert!(h.query_by_label("Collapse").is_none());
}

#[test]
fn rollouts_a_key_pressed_while_the_filter_hides_every_row_is_dropped() {
    // derived: the mock's `moveSel` returns at once when no row is drawn (`if(!rows.length)
    // return`) and its Enter branch needs a drawn selection, so a key pressed over no rows does
    // nothing, then or later.
    let mut h = rollouts();
    key(&mut h, egui::Key::Slash);
    h.get_by_label("Filter rollouts").type_text("zzz");
    h.run_steps(3);
    h.get_by_label_contains("No rollouts match");
    // Leave the field with its text: click the card's words.
    h.get_by_label_contains("No rollouts match").click();
    h.run_steps(3);
    assert!(
        !h.get_by_label("Filter rollouts")
            .accesskit_node()
            .is_focused()
    );
    key(&mut h, egui::Key::ArrowDown);
    key(&mut h, egui::Key::Enter);
    h.get_all_by_label("Clear filter")
        .last()
        .expect("the card's button")
        .click();
    h.run_steps(4);
    wait_until(&mut h, "the row", |h| shown(h, "checkout-api"));
    assert!(
        h.query_by_label("Expand").is_none() && h.query_by_label("Collapse").is_none(),
        "the keys pressed over no rows opened nothing later"
    );
}

#[test]
fn namespaces_keys_pressed_before_a_context_is_open_are_dropped() {
    // derived: the mock's `moveSel` returns at once when no row is drawn; with no context open
    // the Namespaces tab shows only the context picker, so `↓` there selects nothing for later.
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    key(&mut h, egui::Key::ArrowDown);
    key(&mut h, egui::Key::ArrowDown);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the context", |h| has_label(h, "Live, watching"));
    h.get_all_by_label("Namespaces")
        .next()
        .expect("the sidebar entry")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the namespaces", |h| shown(h, "ledger-sync"));
    key(&mut h, egui::Key::Enter);
    assert!(
        scope_is(&h, "All namespaces"),
        "nothing was selected on this list, so Enter scopes nothing"
    );
}
