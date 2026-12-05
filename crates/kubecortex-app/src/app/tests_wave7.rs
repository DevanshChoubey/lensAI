//! The Wave 7 wiring driven through the whole app over the demo fixtures: the assistant icons,
//! `Ctrl+I`, `Ctrl+L`, `Ctrl+,`, the palette entries, the Settings screen, the lock and its idle
//! timer, and Ask why.
//! provenance: derived from docs/plans/wave-7.md ("kubecortex-app wiring", "Lock") and the mock
//! (`design/mock/index.html`: the keyboard map rows `["Ctrl I","Assistant"]` and
//! `["Ctrl L","Lock"]`, `SET_PANES`, the lock states and `data-act="askwhy"`), read 2026-11-29.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{
    AssistantParts, FixtureAuthenticator, FixtureBackend, FixtureHandle, FixtureScript,
    FixtureSignIn, KeyVault, SettingsStore,
};
use kubecortex_core::{AssistantSettings, ObjectRef, ProviderKind, Settings};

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

fn open_staging(h: &mut H) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
}

fn build(mut services: Services) -> (H, Arc<TestClock>) {
    // Never the real keychain: opening the Assistant pane asks the vault whether it exists.
    services.vault.get_or_insert_with(KeyVault::memory);
    let clock = Arc::new(TestClock::default());
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        clock.clone(),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    open_staging(&mut h);
    (h, clock)
}

fn plain() -> H {
    build(Services::default()).0
}

fn signing_in(script: impl IntoIterator<Item = FixtureSignIn>) -> (H, Arc<TestClock>) {
    build(Services {
        authenticator: Some(Arc::new(FixtureAuthenticator::new(script))),
        ..Services::default()
    })
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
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

// Wave 7 step 0 builds the assistant panel, so the rail's Assistant item and the tab bar's icon
// move from drawn disabled ("Not built yet") to live, for that reason and no other. The Settings
// item moves with them: Settings is a screen from this step.
// Changed in Wave 28 (two Assistant items: the rail's and the bar's). derived: Wave 28 mock, owner
// approved 2026-12-06: "The Assistant stays in the top bar (it was in both places)", so one is
// drawn; Settings moved to the sidebar's foot.
#[test]
fn the_assistant_icons_and_settings_item_are_live() {
    let h = plain();
    let items: Vec<_> = h.get_all_by_label("Assistant").collect();
    assert_eq!(items.len(), 1, "the top bar's icon");
    for item in items {
        assert!(!item.accesskit_node().is_disabled());
    }
    assert!(!h.get_by_label("Settings").accesskit_node().is_disabled());
}

#[test]
fn ctrl_i_shows_and_hides_the_panel_and_contacts_nothing() {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let (mut h, _clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(local_model()))),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(KeyVault::memory()),
        ..Services::default()
    });
    ctrl(&mut h, egui::Key::I);
    // The panel's words are the mock's (`.contract`, `.drawer .row`): the host is named by the
    // composer's hint line ("Goes to ..."), not by the contract.
    assert!(shown(&h, "Goes to"), "the composer names the host");
    assert!(shown(
        &h,
        "Nothing goes to the model until you press Send or Ask why"
    ));
    ctrl(&mut h, egui::Key::I);
    assert!(!shown(&h, "Goes to"));
    // Opening and closing the panel, and Settings with its keychain check, send nothing (D6).
    ctrl(&mut h, egui::Key::I);
    ctrl(&mut h, egui::Key::Comma);
    h.run_steps(5);
    assert_eq!(handle.calls(), 0);
}

#[test]
fn with_no_provider_the_panel_says_what_is_still_needed() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::I);
    assert!(shown(&h, "No model is set up"));
    assert!(shown(&h, "Still needed:"));
    h.get_by_label("Set up a model").click();
    h.run_steps(3);
    assert!(shown(&h, "Model provider"), "the Assistant pane opened");
}

fn commands(h: &mut H) {
    ctrl(h, egui::Key::K);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(">");
    h.run_steps(3);
}

#[test]
fn the_palette_lists_ask_the_assistant_and_lock_and_disables_lock_without_a_sign_in() {
    let mut h = plain();
    commands(&mut h);
    assert!(
        !h.get_by_label("Ask the assistant")
            .accesskit_node()
            .is_disabled()
    );
    assert!(h.get_by_label("Lock").accesskit_node().is_disabled());
    let (mut h, _clock) = signing_in([]);
    commands(&mut h);
    assert!(!h.get_by_label("Lock").accesskit_node().is_disabled());
}

#[test]
fn the_palette_entries_open_the_panel_and_lock() {
    let mut h = plain();
    commands(&mut h);
    h.get_by_label("Ask the assistant").click();
    h.run_steps(4);
    assert!(shown(&h, "No model is set up"));
    let (mut h, _clock) = signing_in([]);
    commands(&mut h);
    h.get_by_label("Lock").click();
    h.run_steps(4);
    assert!(shown(&h, "Locked with Ctrl+L."));
}

#[test]
fn ctrl_comma_opens_settings_and_a_sidebar_entry_closes_it() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::Comma);
    assert!(shown(&h, "Appearance"));
    assert!(shown(&h, "Follows the system until you choose."));
    // Wave 19 U11: Settings drops the sidebar, so the way out is a tab.
    h.get_by_label("Namespaces tab").click();
    h.run_steps(3);
    assert!(!shown(&h, "Follows the system until you choose."));
}

#[test]
fn a_pane_that_is_not_built_says_so_in_the_mocks_words() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::Comma);
    for pane in ["Workspaces", "Collections", "Audit", "Backup"] {
        h.get_by_label(pane).click();
        h.run_steps(3);
        assert!(shown(&h, "It is built in a later wave."), "{pane}");
    }
    // Wave 26 builds the MCP server pane (mock state mcp-01): it no longer says "later".
    h.get_by_label("MCP server").click();
    h.run_steps(3);
    assert!(!shown(&h, "It is built in a later wave."));
    assert!(shown(&h, "It is off until you start it"));
}

#[test]
fn the_security_pane_disables_the_lock_where_there_is_no_system_sign_in() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::Comma);
    h.get_by_label("Security").click();
    h.run_steps(3);
    assert!(shown(&h, "No system sign-in is available"));
    let lock = h.get_by_label_contains("Lock (Ctrl+L)");
    assert!(lock.accesskit_node().is_disabled());
    assert!(
        h.get_by_label("Reveal all keys")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn choosing_dark_is_written_to_the_store_and_applied() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::Comma);
    h.get_by_label("Dark").click();
    h.run_steps(4);
    let theme = running(&mut h).api.settings_store().settings().theme;
    assert_eq!(theme, kubecortex_core::Theme::Dark);
    assert!(h.ctx.global_style().visuals.dark_mode);
}

#[test]
fn protected_contexts_come_from_the_settings_at_start() {
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let (mut h, _clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    });
    let protected = running(&mut h).protected.clone();
    assert!(protected.contains(&ContextId("prod-payments".to_owned())));
}

#[test]
fn ctrl_l_does_nothing_where_the_system_offers_no_sign_in() {
    let mut h = plain();
    ctrl(&mut h, egui::Key::L);
    assert!(!shown(&h, "is locked"));
    assert!(shown(&h, "Pods"));
}

#[test]
fn the_lock_hides_the_window_and_unlocks_after_a_cancel_then_a_sign_in() {
    let (mut h, _clock) = signing_in([FixtureSignIn::Cancel, FixtureSignIn::Accept]);
    ctrl(&mut h, egui::Key::L);
    assert!(shown(&h, "is locked"));
    assert!(shown(&h, "does not protect your kubeconfig files"));
    assert!(!shown(&h, "Port forwards"), "the sidebar is not drawn");
    h.get_by_label("Unlock with system sign-in").click();
    wait_until(&mut h, "the cancelled sign-in", |h| {
        has_label(h, "Sign-in cancelled")
    });
    // The card is centred by its last frame's size; let it settle under the new notice.
    h.run_steps(2);
    h.get_by_label("Unlock with system sign-in").click();
    wait_until(&mut h, "the unlock", |h| has_label(h, "Port forwards"));
    assert!(!shown(&h, "is locked"));
}

#[test]
fn the_lock_card_has_the_mocks_words_and_its_buttons_side_by_side() {
    // provenance: observed: design/mock/index.html openLock("manual"): the card's title, the four
    // list items, the two buttons in one row (`display:flex;gap:8px;justify-content:center`) and
    // the footer.
    let (mut h, _clock) = signing_in([]);
    ctrl(&mut h, egui::Key::L);
    h.run_steps(2);
    for text in [
        "KubeCortex AI is locked",
        "Locked with Ctrl+L.",
        "Watches, port forwards and terminals keep running. Terminal text is hidden.",
        "Confirmations that were waiting were cancelled, and revealed values were hidden.",
        "A question the assistant was working on was stopped.",
        "Nothing can be confirmed or changed until you unlock.",
        "Locking hides this window. It does not protect your kubeconfig files.",
    ] {
        assert!(shown(&h, text), "{text}");
    }
    let go = h.get_by_label("Unlock with system sign-in").rect();
    let quit = h.get_by_label("Quit KubeCortex AI").rect();
    assert!((go.center().y - quit.center().y).abs() < 1.0, "one row");
    assert!(quit.min.x > go.max.x, "Quit is right of Unlock");
    assert!(quit.min.x - go.max.x < 12.0, "a gap of 8");
    let centre = SIZE.x / 2.0;
    assert!(
        (f32::midpoint(go.min.x, quit.max.x) - centre).abs() < 40.0,
        "centred"
    );
}

#[test]
fn escape_and_clicks_do_not_dismiss_the_lock() {
    // provenance: observed: design/mock/NOTES.md "Lock gate": "Opaque, not dismissable (Esc and
    // clicks do nothing)".
    let (mut h, _clock) = signing_in([]);
    ctrl(&mut h, egui::Key::L);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    for pos in [egui::pos2(60.0, 300.0), egui::pos2(700.0, 880.0)] {
        h.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    h.run_steps(2);
    assert!(shown(&h, "is locked"));
    assert!(!shown(&h, "Port forwards"));
}

#[test]
fn an_idle_lock_names_the_idle_time_from_the_setting() {
    // provenance: observed: design/mock/index.html openLock("idle") names the 15 minute setting;
    // the 1 h wording is derived from the same sentence with the setting's own label.
    let settings = Settings {
        lock_after: kubecortex_core::LockAfter::Hour1,
        ..Settings::default()
    };
    let (mut h, clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([]))),
        ..Services::default()
    });
    h.run_steps(2);
    clock.advance(60 * 60);
    h.run_steps(3);
    assert!(shown(
        &h,
        "Locked after 1 hour without keyboard or pointer input."
    ));
}

#[test]
fn while_locked_no_key_reaches_the_app() {
    let (mut h, _clock) = signing_in([]);
    ctrl(&mut h, egui::Key::L);
    ctrl(&mut h, egui::Key::K);
    ctrl(&mut h, egui::Key::Comma);
    assert!(shown(&h, "is locked"));
    assert!(!shown(&h, "Appearance"));
    assert!(!running(&mut h).palette.is_open());
}

#[test]
fn locking_drops_the_conversation_and_the_open_settings_stay_hidden() {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let (mut h, _clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(local_model()))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([FixtureSignIn::Accept]))),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(KeyVault::memory()),
    });
    ctrl(&mut h, egui::Key::I);
    running(&mut h).ask_why(ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: kubecortex_core::ResourceKind::Pod,
        name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
    });
    wait_until(&mut h, "the proposal", |h| shown(h, "Review and confirm"));
    ctrl(&mut h, egui::Key::L);
    assert!(shown(&h, "is locked"));
    assert!(format!("{:?}", running(&mut h).w7.assistant).contains("conversations: 0"));
}

#[test]
fn the_idle_timer_locks_after_the_setting_on_the_injected_clock() {
    // provenance: derived from the plan ("Idle: kubecortex-app tracks the last keyboard or pointer
    // input with the injected Clock") and the setting's default, 15 min (the mock's pressed
    // button). 14 min is under it, an input restarts it, 15 min without input locks.
    let (mut h, clock) = build(Services {
        authenticator: Some(Arc::new(FixtureAuthenticator::new([]))),
        ..Services::default()
    });
    h.run_steps(2);
    clock.advance(14 * 60);
    h.run_steps(2);
    assert!(!shown(&h, "is locked"));
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    clock.advance(14 * 60);
    h.run_steps(2);
    assert!(!shown(&h, "is locked"), "the input restarted the idle time");
    clock.advance(60);
    h.run_steps(2);
    assert!(shown(&h, "is locked"));
    // observed: design/mock/index.html openLock("idle"): "Locked after 15 minutes without
    // keyboard or pointer input."
    assert!(shown(
        &h,
        "Locked after 15 minutes without keyboard or pointer input."
    ));
}

#[test]
fn never_turns_the_idle_lock_off() {
    let settings = Settings {
        lock_after: kubecortex_core::LockAfter::Never,
        ..Settings::default()
    };
    let (mut h, clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([]))),
        ..Services::default()
    });
    h.run_steps(2);
    clock.advance(24 * 60 * 60);
    h.run_steps(3);
    assert!(!shown(&h, "is locked"));
}

fn open_crashing_pod(h: &mut H) {
    let app = running(h);
    app.shell.go(NavItem::Pods);
    app.open_pod("payments", "payments-gateway-66b4d7c8f-lm5sd");
}

fn ask_why_app() -> (H, FixtureHandle) {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let (h, _clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(local_model()))),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(KeyVault::memory()),
        ..Services::default()
    });
    (h, handle)
}

#[test]
fn ask_why_on_the_crash_notice_sends_one_turn_and_shows_the_answer() {
    // provenance: derived from docs/plans/wave-7.md (Step 0: "the Ask why button (pod crash
    // notice) to AskWhy") and rule D6: nothing is sent until the click, then one turn of three
    // provider rounds (reads, proposal, answer) per the fixture script.
    let (mut h, handle) = ask_why_app();
    open_crashing_pod(&mut h);
    wait_until(&mut h, "the crash notice", |h| {
        has_label(h, "keeps crashing")
    });
    assert_eq!(handle.calls(), 0);
    h.get_by_label("Ask why").click();
    wait_until(&mut h, "the answer", |h| {
        has_label(h, "Roll back payments-gateway to revision 14")
    });
    assert_eq!(handle.calls(), 3);
    assert!(shown(&h, "Ask why: Pod payments-gateway-66b4d7c8f-lm5sd"));
}

#[test]
fn ask_why_with_no_model_opens_the_setup_notice_and_sends_nothing() {
    let mut h = plain();
    open_crashing_pod(&mut h);
    wait_until(&mut h, "the crash notice", |h| {
        has_label(h, "keeps crashing")
    });
    h.get_by_label("Ask why").click();
    h.run_steps(4);
    assert!(shown(&h, "No model is set up"));
}

#[test]
fn settings_turns_production_off_only_through_the_typed_name_path() {
    // provenance: derived from rule A11 ("Turning the production flag off needs the context name
    // typed and is recorded in Audit"): the Settings action carries the typed text to
    // `Api::turn_off_production`; a wrong name leaves the store, the gate and the rail lock on,
    // the exact name clears all three and adds one activity entry.
    use crate::screens::settings::Action as SettingsAction;
    use kubecortex_core::{ActivityFilter, ActivityKind};
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let (mut h, _clock) = build(Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    });
    let prod = ContextId("prod-payments".to_owned());
    let did = ActivityFilter {
        kind: Some(ActivityKind::Did),
        incident: None,
    };
    let before = running(&mut h).api.twin_activity(&did).len();
    running(&mut h).apply_settings(vec![SettingsAction::TurnOffProduction {
        context: "prod-payments".to_owned(),
        typed: "prod-payment".to_owned(),
    }]);
    let r = running(&mut h);
    assert!(r.api.settings_store().is_protected("prod-payments"));
    assert!(r.api.is_production(&prod));
    assert!(r.protected.contains(&prod));
    assert_eq!(r.api.twin_activity(&did).len(), before);
    r.apply_settings(vec![SettingsAction::TurnOffProduction {
        context: "prod-payments".to_owned(),
        typed: "prod-payments".to_owned(),
    }]);
    assert!(!r.api.settings_store().is_protected("prod-payments"));
    assert!(!r.api.is_production(&prod));
    assert!(!r.protected.contains(&prod));
    assert_eq!(r.api.twin_activity(&did).len(), before + 1);
}
