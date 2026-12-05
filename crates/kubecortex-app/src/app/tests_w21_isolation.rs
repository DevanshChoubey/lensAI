//! Wave 21: contexts with open tabs do not leak into each other. Every test opens `staging-eu`,
//! then `prod-payments`, with staging's session still running (parked), and checks that something
//! that belongs to one never lands on, or acts against, the other.
//!
//! provenance: derived from rule A5 (`docs/engineering-rules.md`: a confirmed action is bound to
//! its context; switching context cancels pending confirmations), rule A10, and NOTES "Wave 21"
//! X2 and X5. Object names are the demo fixtures'.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_h7_assistant::{frames, open_dialog, running, shown, with_card};
use super::*;
use crate::palette::Choice;
use crate::screens::assistant::PanelEvent;
use crate::shell::Screen;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use kubecortex_core::{Action, ObjectRef, ResourceKind};

pub(super) type H = Harness<'static, App>;

pub(super) const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";

pub(super) fn id(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

pub(super) fn staging() -> H {
    let app = App::new(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h
}

pub(super) fn pods(h: &mut H) {
    running(h).shell.go(NavItem::Pods);
    wait_until(h, "the pods", |h| shown(h, POD));
}

/// Both contexts open: staging-eu first, prod-payments on show.
fn both() -> H {
    let mut h = staging();
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 4);
    h
}

fn staging_pod() -> ObjectRef {
    ObjectRef {
        context: id("staging-eu"),
        namespace: Some("checkout".to_owned()),
        kind: ResourceKind::Pod,
        name: POD.to_owned(),
    }
}

/// Clicks at `at` and presses Alt+3 (prod-payments) in one frame.
fn click_and_switch(h: &mut H, at: egui::Pos2) {
    press_and_switch(h, at, egui::PointerButton::Primary);
}

/// The same with the middle button (open in a new tab).
pub(super) fn middle_click_and_switch(h: &mut H, at: egui::Pos2) {
    press_and_switch(h, at, egui::PointerButton::Middle);
}

fn press_and_switch(h: &mut H, at: egui::Pos2, which: egui::PointerButton) {
    h.hover_at(at);
    h.run_steps(2);
    let key = |pressed| egui::Event::Key {
        key: egui::Key::Num3,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: which,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut()
        .events
        .extend([button(true), button(false), key(true), key(false)]);
    h.step();
    frames(h, 6);
}

// The rows on screen are the context's own while the other context's lists keep running.
#[test]
fn the_rows_on_show_are_never_the_parked_contexts() {
    let mut h = both();
    let r = running(&mut h);
    assert_eq!(r.parked_ids(), vec![id("staging-eu")]);
    r.shell.go(NavItem::Pods);
    frames(&mut h, 20);
    assert!(!shown(&h, POD), "staging's pod is not listed under prod");
    running(&mut h).open_context(id("staging-eu"));
    running(&mut h).shell.go(NavItem::Pods);
    wait_until(&mut h, "staging's pods again", |h| shown(h, POD));
}

// A namespace picked in one context, with the switch in the same frame: the pick reaches the
// shell a frame later, when the other context is open.
#[test]
fn a_namespace_picked_as_the_context_changes_does_not_scope_the_other_one() {
    let mut h = staging();
    pods(&mut h);
    h.get_by_label("Namespace scope: All namespaces").click();
    h.run_steps(4);
    let row = h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "checkout");
    let at = row.rect().center();
    click_and_switch(&mut h, at);
    let r = running(&mut h);
    assert_eq!(r.current, Some(id("prod-payments")));
    assert_eq!(r.scope, NamespaceScope::All);
}

// A row clicked in one context, with the switch in the same frame: its pod is not looked up in the
// other context.
#[test]
fn a_pod_clicked_as_the_context_changes_is_not_opened_on_the_other_one() {
    let mut h = staging();
    pods(&mut h);
    let row = h.get_all_by_label(POD).next().expect("a row");
    let at = row.rect().center();
    click_and_switch(&mut h, at);
    let r = running(&mut h);
    assert_eq!(r.current, Some(id("prod-payments")));
    assert!(r.detail.is_none(), "no pod of prod was asked for");
    assert_eq!(r.screens.selected_pod(), None);
}

/// Hands `events`, raised while the open context was drawn, to the app as a frame does.
fn settle(r: &mut Running, events: Vec<ShellEvent>) {
    let drawn = r.current.clone();
    let mut events = Some(events);
    egui::__run_test_ui(|ui| {
        if let Some(events) = events.take() {
            r.settle(ui, (drawn.clone(), events, Vec::new()), &[], None);
        }
    });
}

// What the shell reported about the context that was drawn is dropped once another is open.
#[test]
fn a_scope_change_after_a_switch_in_the_same_frame_is_dropped() {
    let mut h = both();
    let r = running(&mut h);
    settle(
        r,
        vec![
            ShellEvent::ContextSelected(id("staging-eu")),
            ShellEvent::ScopeChanged(NamespaceScope::One("payments".to_owned())),
        ],
    );
    assert_eq!(r.current, Some(id("staging-eu")));
    assert_eq!(r.scope, NamespaceScope::All);
}

// Every way to another context cancels a pending confirmation (rule A5).
#[test]
fn every_way_to_another_context_cancels_a_pending_confirmation() {
    type Way = (&'static str, fn(&mut Running));
    let prod = || id("prod-payments");
    let ways: [Way; 7] = [
        ("a tab of another group", |r| {
            settle(r, vec![ShellEvent::ContextSelected(id("prod-payments"))]);
        }),
        ("the group label", |r| {
            let events = r.shell.show_context(&id("prod-payments"));
            settle(r, events);
        }),
        ("Open in new tab on another context", |r| {
            let events = r
                .shell
                .open_in_new_tab(&id("prod-payments"), NavItem::Overview);
            settle(r, events);
        }),
        ("the context's last tab closes", |r| {
            let events = r.shell.close_context_tabs(&id("staging-eu"));
            settle(r, events);
        }),
        ("the palette", |r| {
            egui::__run_test_ui(|ui| r.run(ui, Choice::Context(id("prod-payments"))));
        }),
        ("the palette's command", |r| {
            let command = crate::palette::Command::SwitchContext(id("prod-payments"));
            egui::__run_test_ui(|ui| r.run(ui, Choice::Command(command.clone())));
        }),
        ("the assistant panel", |r| {
            r.apply_panel(vec![PanelEvent::SwitchContext(id("prod-payments"))]);
        }),
    ];
    for (way, go) in ways {
        let mut h = both();
        running(&mut h).open_context(id("staging-eu"));
        frames(&mut h, 2);
        let r = running(&mut h);
        assert!(r.confirm.request(&r.api, Action::DeletePod, staging_pod()));
        go(r);
        assert_eq!(r.current, Some(prod()), "{way}");
        assert!(!r.confirm.is_open(), "{way}");
    }
}

// What names an object of another context does nothing: no editor, no shell.
#[test]
fn an_object_of_a_parked_context_cannot_be_edited_or_entered_from_the_one_on_show() {
    let mut h = both();
    let r = running(&mut h);
    r.open_editor(staging_pod());
    assert!(r.w5.edit.is_none());
    r.open_pod_shell(staging_pod());
    assert!(r.w5.picker.is_none());
    assert!(r.w5.dock.rows().is_empty(), "no terminal was started");
}

// A port forward's dialog names the context it was opened in, and goes with it.
#[test]
fn a_forward_dialog_does_not_wait_for_its_context_to_come_back() {
    let mut h = staging();
    assert!(running(&mut h).open_forward(&staging_pod()));
    frames(&mut h, 2);
    let r = running(&mut h);
    assert!(r.screens.modal_open(Screen::PortForwards));
    r.open_context(id("prod-payments"));
    assert!(!r.screens.modal_open(Screen::PortForwards));
    r.open_context(id("staging-eu"));
    assert!(!r.screens.modal_open(Screen::PortForwards));
}

// A pod opened by a link to another context opens among that context's tabs.
#[test]
fn a_screen_opened_right_after_a_switch_opens_in_the_new_contexts_tabs() {
    let mut h = staging();
    let before = running(&mut h).shell.tabs_in(&id("staging-eu"));
    let r = running(&mut h);
    r.open_context(id("prod-payments"));
    r.go(NavItem::Events);
    assert_eq!(r.shell.tabs_in(&id("staging-eu")), before);
    assert!(
        r.shell
            .tabs_in(&id("prod-payments"))
            .contains(&NavItem::Events)
    );
    frames(&mut h, 3);
    assert_eq!(running(&mut h).shell.current(), NavItem::Events);
}

// A proposal's review that answers after the context changed never opens its dialog there.
#[test]
fn a_review_that_answers_after_a_switch_does_not_open_over_the_other_context() {
    let mut h = with_card(false);
    h.get_by_label("Review and confirm").click_accesskit();
    // One frame starts the review; the switch comes before its answer is taken.
    h.step();
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 40);
    assert!(!running(&mut h).confirm.is_open());
    assert!(!shown(&h, "Roll back release?"));
}

// The proposal of one context, reviewed while another is on show, is refused.
#[test]
fn a_proposal_is_not_reviewed_from_another_context() {
    let mut h = with_card(false);
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 4);
    if let Some(button) = h.query_by_label("Review and confirm") {
        button.click_accesskit();
    }
    frames(&mut h, 40);
    assert!(!running(&mut h).confirm.is_open());
}

// An open assistant confirmation is cancelled by the switch, and coming back does not revive it.
#[test]
fn an_assistant_confirmation_does_not_come_back_with_its_context() {
    let mut h = with_card(false);
    open_dialog(&mut h);
    running(&mut h).open_context(id("prod-payments"));
    running(&mut h).open_context(id("staging-eu"));
    frames(&mut h, 10);
    assert!(!running(&mut h).confirm.is_open());
}

// "Send again" repeats a question on the conversation's own context.
#[test]
fn sending_a_question_again_stays_on_its_own_context() {
    let mut h = with_card(false);
    running(&mut h).apply_panel(vec![PanelEvent::Send("Why is checkout slow?".to_owned())]);
    frames(&mut h, 40);
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 2);
    running(&mut h).apply_panel(vec![PanelEvent::Resend]);
    assert_eq!(
        running(&mut h).w7.assistant.selected_context(),
        Some(&id("staging-eu"))
    );
}
