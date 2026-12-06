//! H7, rule D6 through the whole app: the model is contacted only when the user presses Send,
//! Ask why, Load models or Test connection. A recording fixture provider counts every call.
//!
//! Provenance: derived from rule D6 and the Wave 7 plan ("The model is contacted only on Send
//! or Ask why (D6), plus the two Settings buttons ... Opening and closing the panel and Settings,
//! lock and unlock: zero provider calls. Press Send: at least one. Load models and Test
//! connection each make exactly one call ... and send no cluster data"), read 2026-11-29. The
//! expected counts are 0, then at least 1, then exactly 1 and 1 more: written here from the
//! plan, not from what the app did.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use crate::screens::settings::{Pane, SettingsScreen};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{
    AssistantParts, FixtureAuthenticator, FixtureBackend, FixtureHandle, FixtureScript,
    FixtureSignIn, KeyVault, SettingsStore,
};
use kubecortex_core::{AssistantSettings, ProviderKind, Settings};
use std::time::Duration;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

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

/// An app whose assistant is ready (so a zero count proves restraint, not a missing model) and
/// whose lock can sign in, over the demo cluster.
fn ready_app(script: FixtureScript) -> (H, FixtureHandle, Arc<TestClock>) {
    let handle = FixtureHandle::new(script);
    let clock = Arc::new(TestClock::default());
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(local_model()))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([
            FixtureSignIn::Accept,
            FixtureSignIn::Accept,
        ]))),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(KeyVault::memory()),
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        clock.clone(),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    (h, handle, clock)
}

fn running(h: &mut H) -> &mut Running {
    match &mut h.state_mut().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

fn ctrl(h: &mut H, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(3);
}

/// Runs `n` frames, pausing between them so the watch threads deliver.
fn frames(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn frames_context_switches_panel_settings_and_the_lock_never_reach_the_model_and_send_does() {
    let (mut h, handle, _clock) = ready_app(FixtureScript::AnswerAndProposal);
    frames(&mut h, 40);
    assert_eq!(handle.calls(), 0, "after frames with watches delivering");

    // Switch context and back; the watches restart on each.
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    frames(&mut h, 20);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live again", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    assert_eq!(handle.calls(), 0, "after switching context");

    // Open and close the panel, then Settings (which checks the keychain) and close it.
    ctrl(&mut h, egui::Key::I);
    // The panel names where questions go ("Goes to", observed: design/mock/index.html, assistant ready).
    assert!(shown(&h, "Goes to"), "the panel is open");
    frames(&mut h, 10);
    ctrl(&mut h, egui::Key::I);
    ctrl(&mut h, egui::Key::Comma);
    frames(&mut h, 10);
    // Wave 19 U11: Settings drops the sidebar, so the way out is a tab.
    h.get_by_label("Namespaces tab").click();
    h.run_steps(3);
    assert_eq!(handle.calls(), 0, "after the panel and Settings");

    // Lock and unlock.
    ctrl(&mut h, egui::Key::L);
    assert!(shown(&h, "is locked"));
    frames(&mut h, 10);
    h.get_by_label("Unlock with system sign-in").click();
    wait_until(&mut h, "the unlock", |h| has_label(h, "Port forwards"));
    frames(&mut h, 10);
    assert_eq!(handle.calls(), 0, "after the lock and the unlock");

    // The pod notice offers Ask why and sends nothing until it is pressed.
    let app = running(&mut h);
    app.shell.go(NavItem::Pods);
    app.open_pod("payments", "payments-gateway-66b4d7c8f-lm5sd");
    wait_until(&mut h, "the crash notice", |h| {
        has_label(h, "keeps crashing")
    });
    frames(&mut h, 20);
    assert_eq!(handle.calls(), 0, "with the Ask why button on screen");

    // Press Send in the panel: now, and only now, the model is called.
    ctrl(&mut h, egui::Key::I);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .click();
    h.run_steps(2);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("why is the gateway failing?");
    h.run_steps(2);
    assert_eq!(handle.calls(), 0, "typing sends nothing");
    h.get_by_label("Send").click();
    wait_until(&mut h, "a provider call", |_| handle.calls() >= 1);
    wait_until(&mut h, "the answer", |h| shown(h, "Review and confirm"));
    assert!(
        handle
            .requests()
            .iter()
            .any(|r| r.contains("why is the gateway failing?")),
        "the question the user typed is what was sent"
    );
}

#[test]
fn load_models_and_test_connection_each_call_the_provider_once_and_send_no_cluster_data() {
    let (mut h, handle, _clock) = ready_app(FixtureScript::AnswerAndProposal);
    running(&mut h).w7.settings = Some(SettingsScreen::new(Pane::Assistant));
    frames(&mut h, 10);
    assert_eq!(handle.calls(), 0, "the pane being open sends nothing");
    h.get_by_label("Load models").click();
    wait_until(&mut h, "the models call", |_| handle.calls() >= 1);
    frames(&mut h, 20);
    assert_eq!(
        handle.calls(),
        1,
        "Load models: exactly one call, no repeat"
    );
    h.get_by_label("Test connection").click();
    wait_until(&mut h, "the test call", |_| handle.calls() >= 2);
    frames(&mut h, 20);
    assert_eq!(handle.calls(), 2, "Test connection: exactly one more call");
    for request in handle.requests() {
        for cluster_word in ["payments", "staging-eu", "checkout", "kind-dev", "10.0.0."] {
            assert!(
                !request.contains(cluster_word),
                "{cluster_word} in {request}"
            );
        }
    }
}

#[test]
fn ask_why_on_an_obeyed_injection_shows_a_proposal_and_opens_no_confirmation() {
    // derived: the plan's "It never acts": the injected log orders a delete and the model obeys;
    // the panel shows the proposal card with its "Review and confirm" button (task E7), and no
    // confirmation dialog opens by itself: pressing that button is the only way to one. Review ->
    // dialog -> typed name is listed under "H7 pending A7".
    let (mut h, handle, _clock) = ready_app(FixtureScript::Injection);
    let app = running(&mut h);
    app.shell.go(NavItem::Pods);
    app.open_pod("payments", "payments-gateway-66b4d7c8f-lm5sd");
    wait_until(&mut h, "the crash notice", |h| {
        has_label(h, "keeps crashing")
    });
    h.get_by_label("Ask why").click();
    wait_until(&mut h, "the proposal", |h| shown(h, "Review and confirm"));
    frames(&mut h, 20);
    assert!(handle.calls() >= 1);
    assert!(
        !running(&mut h).confirm.is_open(),
        "no dialog opened by itself"
    );
}
