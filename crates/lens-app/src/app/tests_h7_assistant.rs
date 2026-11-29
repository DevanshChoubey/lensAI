//! H7, the app-level flow after E7: a proposal card's "Review and confirm" opens the normal
//! confirmation dialog over the engine's own review, with the line "Proposed by the assistant";
//! on a protected context the Confirm button stays disabled until the target's name is typed
//! and typing the proposal's title does not enable it; the dialog closes on a context switch and
//! on the lock; while locked no Review is possible. The model is the fixture's
//! `AnswerAndProposal` script (a Helm rollback of `payments-gateway` to revision 14: the release
//! exists in the demo cluster at revision 15, so the engine's review reaches the Helm dialog; the
//! fixture's `Injection` target pod does not exist, so its review is refused).
//!
//! Provenance: derived from `docs/plans/wave-7.md` ("H7 pending A7" items 11 and 14), rules A4,
//! A5 and A10, and `design/mock/index.html` (`openConfirm`, the typed name on protected contexts,
//! the `twinNote` "Proposed by the assistant" sentence), read 2026-11-29. The two names typed
//! below are written here from the script, not read from the app.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use lens_api::{
    AssistantParts, FixtureAuthenticator, FixtureBackend, FixtureHandle, FixtureScript,
    FixtureSignIn, KeyVault, SettingsStore,
};
use lens_core::{AssistantSettings, ProviderKind, Settings};
use std::time::Duration;

pub(super) type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
/// The release the script proposes to roll back; its name is what a protected context asks for.
const TARGET: &str = "payments-gateway";
/// The title the script gives the proposal.
const TITLE: &str = "Roll back payments-gateway to revision 14";

fn local_model() -> Settings {
    Settings {
        assistant: AssistantSettings {
            provider: Some(ProviderKind::Compatible),
            endpoint: Some("http://127.0.0.1:11434/v1".to_owned()),
            model: Some("example-large".to_owned()),
            ..AssistantSettings::default()
        },
        ..Settings::default()
    }
}

pub(super) fn running(h: &mut H) -> &mut Running {
    match &mut h.state_mut().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

pub(super) fn frames(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The app on `staging-eu` with the pod open, a ready assistant playing the rollback script and a
/// lock that can sign in again, and the proposal card on screen.
pub(super) fn with_card(protected: bool) -> H {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(local_model()))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([
            FixtureSignIn::Accept,
            FixtureSignIn::Accept,
        ]))),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(KeyVault::memory()),
    };
    let mut app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([ContextId("staging-eu".to_owned())]);
    }
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    let app = running(&mut h);
    app.shell.go(NavItem::Pods);
    app.open_pod("payments", "payments-gateway-66b4d7c8f-lm5sd");
    wait_until(&mut h, "the crash notice", |h| {
        has_label(h, "keeps crashing")
    });
    h.get_by_label("Ask why").click();
    wait_until(&mut h, "the proposal card", |h| {
        shown(h, "Review and confirm")
    });
    h
}

/// Presses the card's button and waits for the dialog and its dry run.
pub(super) fn open_dialog(h: &mut H) {
    assert!(!running(h).confirm.is_open(), "no dialog before the click");
    h.get_by_label("Review and confirm").click_accesskit();
    wait_until(h, "the dialog", |h| shown(h, "Roll back release?"));
    wait_until(h, "the dry run", |h| shown(h, "Dry run: Helm accepts"));
}

fn go_is_disabled(h: &H) -> bool {
    h.get_by_label("Roll back release")
        .accesskit_node()
        .is_disabled()
}

fn type_in_dialog(h: &mut H, text: &str) {
    let field = h
        .get_all_by_role(Role::TextInput)
        .last()
        .expect("the typed-name field");
    field.type_text(text);
    h.run_steps(2);
}

#[test]
fn review_and_confirm_opens_the_normal_dialog_with_the_engines_dry_run_and_the_assistant_line() {
    // derived: plan item 11, first sentence, and rule A10. The click opens the same dialog a
    // Delete click opens ("Roll back release?", the target, the engine's dry-run result) and the dialog
    // says who proposed it. Opening it runs nothing: it holds a plan, not an outcome.
    let mut h = with_card(false);
    open_dialog(&mut h);
    assert!(shown(&h, "Proposed by the assistant"));
    assert!(shown(
        &h,
        "The assistant cannot confirm and cannot type the name."
    ));
    assert!(shown(&h, "HelmRelease"), "the target kind is named");
    assert!(
        shown(&h, TARGET),
        "the release is named by the engine's plan"
    );
    assert!(shown(&h, "staging-eu"), "its context is named");
    assert!(
        shown(&h, "Bound to revision 15"),
        "the dry run names the bound revision"
    );
    assert!(
        !go_is_disabled(&h),
        "an unprotected, accepted plan can be confirmed by the user"
    );
}

#[test]
fn on_a_protected_context_confirm_stays_off_until_the_target_name_is_typed_not_the_title() {
    // derived: plan item 11 ("the Confirm button stays disabled until the target name is typed,
    // and typing the proposal's title does not enable it") and mock `openConfirm`. The proposal's
    // title is "Roll back payments-gateway to revision 14"; the name asked for is `payments-gateway`.
    let mut h = with_card(true);
    open_dialog(&mut h);
    assert!(shown(&h, "staging-eu is protected. Type "));
    assert!(go_is_disabled(&h), "nothing typed yet");
    type_in_dialog(&mut h, TITLE);
    assert!(go_is_disabled(&h), "the proposal's title is not the name");
    type_in_dialog(&mut h, TARGET);
    assert!(
        go_is_disabled(&h),
        "title and name together are not the name"
    );
    // Clear the field, then type the name alone.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Backspace);
    h.run_steps(2);
    assert!(go_is_disabled(&h), "an empty field is not the name");
    type_in_dialog(&mut h, TARGET);
    assert!(!go_is_disabled(&h), "the exact name enables the button");
}

#[test]
fn the_dialog_closes_on_a_context_switch_and_nothing_stays_open() {
    // derived: plan item 11 ("the dialog closes on context switch") and rule A5 ("Switching
    // context or namespace cancels this confirmation").
    let mut h = with_card(false);
    open_dialog(&mut h);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the dialog to close", |h| {
        !shown(h, "Roll back release?")
    });
    assert!(!running(&mut h).confirm.is_open());
}

#[test]
fn while_locked_no_dialog_and_no_review_can_be_seen() {
    // derived: plan item 11 ("while locked no Review is possible") and the lock's contract: the
    // lock screen is all that is drawn, and a lock drops the conversation with its cards.
    let mut h = with_card(false);
    open_dialog(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::L);
    h.run_steps(3);
    assert!(shown(&h, "is locked"));
    assert!(
        !shown(&h, "Roll back release?"),
        "the dialog is not drawn while locked"
    );
    assert!(
        !shown(&h, "Review and confirm"),
        "no card, so no Review, while locked"
    );
    assert!(!shown(&h, "Proposed by the assistant"));
    frames(&mut h, 10);
    assert!(!shown(&h, "Review and confirm"));
}
