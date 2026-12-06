//! Settings screen tests. Expected values are the mock's words and states, read from
//! `design/mock/index.html` (`SET_PANES`, `SCREENS.settings`) on 2026-11-29, or the plan's rules
//! (D6, D7, C5); none is copied from this code's output.

use super::*;
use crate::theme::Theme;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_core::{AssistantSettings, LockWhy, SettingValue, SignInAttempt};

pub(super) struct Fixture {
    pub(super) screen: SettingsScreen,
    pub(super) data: SettingsData,
    pub(super) actions: Vec<Action>,
}

pub(super) type H = Harness<'static, Fixture>;

pub(super) fn data() -> SettingsData {
    SettingsData {
        settings: Settings::default(),
        issues: Vec::new(),
        status: AssistantStatus::NotConfigured {
            missing: vec![SetupStep::ChooseProvider],
        },
        keychain: KeychainState::NoKey,
        lock: LockState::Unlocked,
        applied: Settings::default().applied(),
        contexts: vec!["staging-eu".to_owned(), "prod-payments".to_owned()],
        note: None,
        metrics: Vec::new(),
        zone: crate::shell::ClockZone::Utc,
        ai: None,
    }
}

use kubecortex_core::SetupStep;

pub(super) fn open(pane: Pane, data: SettingsData) -> H {
    let fixture = Fixture {
        screen: SettingsScreen::new(pane),
        data,
        actions: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 1400.0))
        .build_ui_state(
            |ui, f: &mut Fixture| {
                if crate::test_support::ready(ui.ctx()) {
                    let theme = Theme::light();
                    let actions = f.screen.show(ui, &f.data.view(&theme));
                    f.actions.extend(actions);
                }
            },
            fixture,
        );
    h.run_steps(3);
    h
}

pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

pub(super) fn disabled(h: &H, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn the_key_never_appears_in_debug_output() {
    // provenance: derived from rule D7 ("the key is never echoed back, logged or shown in Debug")
    // and the plan's "ApiKey has no Debug": the typed text is held in `KeyText`, so neither the
    // screen's state nor the action that carries it prints it.
    let mut screen = SettingsScreen::new(Pane::Assistant);
    screen.key = KeyText("sk-fictional-12345".to_owned());
    assert!(!format!("{screen:?}").contains("sk-fictional"));
    let action = Action::SaveKey(screen.key.take());
    assert!(!format!("{action:?}").contains("sk-fictional"));
    assert!(screen.key.is_blank(), "the field is emptied at once");
}

#[test]
fn text_size_and_density_are_live_choices_that_send_the_change() {
    // provenance: observed: design/mock/index.html SET_PANES.appearance after the close-out edit of
    // 2026-11-29: Small, Default, Large and Compact, Comfortable are enabled buttons (`data-act`
    // text-* and density-*); the pressed one is the saved value (Default and Compact).
    let mut h = open(Pane::Appearance, data());
    for label in ["Small", "Default", "Large", "Compact", "Comfortable"] {
        assert!(!disabled(&h, label), "{label}");
    }
    assert!(!shown(&h, "Not applied yet"));
    h.get_by_label("Large").click();
    h.run_steps(2);
    h.get_by_label("Comfortable").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![
            Action::Set(Change::TextSize(TextSize::Large)),
            Action::Set(Change::Density(Density::Comfortable)),
        ]
    );
}

#[test]
fn watch_reconnect_is_disabled_because_the_engine_cannot_apply_it() {
    // provenance: observed: design/mock/index.html SET_PANES.clusters (the buttons are disabled
    // with the reason); docs/interface-requests.md row "Text size, density and watch reconnect".
    let h = open(Pane::Clusters, data());
    for label in ["5 s", "15 s", "60 s"] {
        assert!(disabled(&h, label), "{label}");
    }
}

#[test]
fn high_contrast_is_disabled_with_the_later_wave_reason() {
    // provenance: observed: design/mock/index.html SET_PANES.appearance, High contrast button.
    let h = open(Pane::Appearance, data());
    assert!(disabled(&h, "High contrast"));
    assert!(!disabled(&h, "Light") && !disabled(&h, "System"));
}

#[test]
fn choosing_a_theme_asks_the_app_to_write_it() {
    let mut h = open(Pane::Appearance, data());
    h.get_by_label("Dark").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::Theme(ThemeChoice::Dark))]
    );
}

/// The AI tools' data with the server off and nothing registered (mock state mcp-01).
pub(super) fn ai_off() -> ai::AiData {
    let socket = std::path::PathBuf::from("/run/user/1000/kubecortex/mcp.sock");
    ai::AiData {
        indicator: kubecortex_core::McpIndicator::Off,
        config: kubecortex_api::mcp_client_config(
            std::path::Path::new("/opt/example/kubecortex-mcp-bridge"),
            &socket,
            "<token>",
        ),
        socket,
        started: None,
        clients: Vec::new(),
        exposed: Vec::new(),
        contexts: Vec::new(),
        activity: Vec::new(),
        proposals: Vec::new(),
        tools: kubecortex_api::Api::mcp_tools(),
        shown: None,
        stopped: None,
        revoked: None,
        cli_tools: Vec::new(),
        detection: None,
        cli_note: None,
    }
}

#[test]
fn a_pane_that_is_not_built_shows_the_mocks_words_with_disabled_controls() {
    // provenance: observed: design/mock/index.html SET_PANES.backup, .workspaces. The MCP server
    // pane is built from Wave 26 (mock state mcp-01): off until the user starts it, Start live,
    // and still none of the mock's fictional clients drawn.
    let mut d = data();
    d.ai = Some(ai_off());
    let h = open(Pane::Mcp, d);
    assert!(!shown(&h, "It is built in a later wave."));
    assert!(shown(&h, "It is off until you start it"));
    let start = h.get_all_by_label_contains("Start").next().expect("Start");
    assert!(
        !start.accesskit_node().is_disabled(),
        "Start is the user's action (D6)"
    );
    assert!(
        !shown(&h, "terminal-agent"),
        "the mock's fictional clients are not drawn"
    );
    let h = open(Pane::Backup, data());
    assert!(disabled(&h, "Export to file") && disabled(&h, "Import from file"));
    let h = open(Pane::Workspaces, data());
    assert!(shown(&h, "A workspace remembers open tabs"));
    assert!(!shown(&h, "Payments on-call"));
}

#[test]
fn security_without_a_system_sign_in_disables_the_lock_rows() {
    // provenance: observed: design/mock/index.html SET_PANES.security with S.lockst="unavail":
    // Lock disabled, the warn notice, the three idle buttons disabled and none pressed.
    let mut d = data();
    d.lock = LockState::Unavailable;
    let h = open(Pane::Security, d);
    assert!(shown(&h, "No system sign-in is available"));
    assert!(shown(&h, "A lock needs something to unlock it"));
    assert!(disabled(&h, "Lock (Ctrl+L)"));
    for label in ["Never", "15 min", "1 h"] {
        assert!(disabled(&h, label), "{label}");
    }
    assert!(disabled(&h, "Reveal all keys"));
    assert!(!disabled(&h, "Reveal one key at a time"));
}

#[test]
fn security_with_a_sign_in_locks_and_writes_the_idle_time() {
    // provenance: observed: design/mock/index.html SET_PANES.security with S.lockst="idle".
    let mut h = open(Pane::Security, data());
    assert!(!shown(&h, "No system sign-in is available"));
    assert!(!disabled(&h, "Lock (Ctrl+L)"));
    h.get_by_label("1 h").click();
    h.get_by_label_contains("Lock (Ctrl+L)").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![
            Action::Set(Change::LockAfter(LockAfter::Hour1)),
            Action::Lock
        ]
    );
}

#[test]
fn the_keychain_missing_state_offers_check_again_and_no_key_field() {
    // provenance: observed: design/mock/index.html SET_PANES.assistant with S.kc="missing".
    let mut d = data();
    d.keychain = KeychainState::Unavailable {
        reason: "No Secret Service is running.".to_owned(),
    };
    let mut h = open(Pane::Assistant, d);
    assert!(shown(&h, "The system keychain is not available"));
    assert!(shown(
        &h,
        "keeps keys nowhere else: not in memory for the session"
    ));
    assert!(
        !shown(&h, "Save to the system keychain"),
        "no key field and no Save while there is no keychain"
    );
    h.get_by_label("Check again").click();
    h.run_steps(2);
    assert_eq!(h.state().actions, vec![Action::CheckKeychain]);
}

#[test]
fn saving_a_key_hands_it_over_once_and_never_shows_it() {
    // provenance: derived from rule D7 and the mock's "Save to the system keychain": the field is
    // empty after Save, the typed text appears in no label, and Save is off while it is blank.
    let mut h = open(Pane::Assistant, data());
    assert!(disabled(&h, "Save to the system keychain"));
    h.state_mut().screen.key = KeyText("sk-fictional-12345".to_owned());
    h.run_steps(2);
    assert!(!shown(&h, "sk-fictional"), "a password field shows no text");
    h.get_by_label("Save to the system keychain").click();
    h.run_steps(2);
    let actions = std::mem::take(&mut h.state_mut().actions);
    assert_eq!(actions.len(), 1);
    let Some(Action::SaveKey(key)) = actions.into_iter().next() else {
        panic!("Save asks the app to save the key");
    };
    assert_eq!(key.into_inner(), "sk-fictional-12345");
    assert!(h.state().screen.key.is_blank());
    assert!(!shown(&h, "sk-fictional"));
}

#[test]
fn a_saved_key_offers_replace_and_remove_and_names_the_provider_host() {
    // provenance: observed: design/mock/index.html SET_PANES.assistant, the saved-key row.
    let mut d = data();
    d.keychain = KeychainState::KeySaved;
    d.status = AssistantStatus::Ready {
        provider: kubecortex_core::ProviderLabel {
            kind: ProviderKind::Compatible,
            host: "api.example.com".to_owned(),
            local: false,
        },
        model: "example-large".to_owned(),
        key: kubecortex_core::KeyState::InKeychain,
    };
    let mut h = open(Pane::Assistant, d);
    assert!(shown(&h, "sent anywhere except api.example.com."));
    h.get_by_label("Remove").click();
    h.run_steps(2);
    assert_eq!(h.state().actions, vec![Action::RemoveKey]);
    h.get_by_label("Replace").click();
    h.run_steps(2);
    assert!(shown(&h, "Save to the system keychain") && shown(&h, "Cancel"));
}

#[test]
fn with_no_provider_the_model_row_is_off_and_nothing_is_pressed() {
    // provenance: observed: design/mock/index.html SET_PANES.assistant with S.asst="nokey".
    let h = open(Pane::Assistant, data());
    assert!(disabled(&h, "Load models") && disabled(&h, "Test connection"));
    assert!(shown(
        &h,
        "Both buttons contact the provider. They send no cluster data."
    ));
    for choice in ProviderKind::ALL {
        let node = h.get_by_label(choice.label());
        assert!(!node.accesskit_node().is_disabled());
    }
}

#[test]
fn the_logs_row_names_the_protected_contexts() {
    // provenance: observed: design/mock/index.html SET_PANES.assistant, "Also on protected
    // contexts (" + the protected names + ")".
    let mut d = data();
    d.settings.protected.insert("prod-payments".to_owned());
    d.settings.assistant = AssistantSettings {
        provider: Some(ProviderKind::Compatible),
        ..AssistantSettings::default()
    };
    let mut h = open(Pane::Assistant, d);
    assert!(shown(&h, "Also on protected contexts (prod-payments)"));
    h.get_by_label_contains("Also on protected contexts")
        .click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::LogsOnProtected(true))]
    );
}

#[test]
fn opening_every_pane_asks_for_nothing() {
    // provenance: derived from rule D6: opening Settings is not a user action on the model.
    for pane in Pane::ALL {
        let h = open(pane, data());
        assert!(h.state().actions.is_empty(), "{}", pane.title());
    }
}

#[test]
fn the_agent_pane_lists_the_catalog_from_the_backend() {
    // provenance: observed: design/mock/index.html SET_PANES.agent (table of capability, risk,
    // why it stops); the rows come from kubecortex_api::capabilities().
    let h = open(Pane::Agent, data());
    assert!(shown(&h, "Why it stops"));
    assert!(shown(&h, "k8s.deleteResource"));
    assert!(shown(&h, "capabilities need confirmation."));
}

#[test]
fn the_lock_phrases_follow_the_mock() {
    // provenance: observed: design/mock/index.html openLock: idle -> "Locked after 15 minutes
    // without keyboard or pointer input.", manual -> "Locked with Ctrl+L.".
    assert_eq!(
        crate::lock::because(LockWhy::Idle, LockAfter::Min15),
        "Locked after 15 minutes without keyboard or pointer input."
    );
    assert_eq!(
        crate::lock::because(LockWhy::Manual, LockAfter::Min15),
        "Locked with Ctrl+L."
    );
    let _ = SignInAttempt::None;
}

#[test]
fn watch_reconnect_shows_the_engines_reason_and_is_disabled() {
    // provenance: observed: coordinator note for C7 (2026-11-29): the engine marks watch
    // reconnect Unsupported with a reason; the pane shows that reason and draws the buttons off.
    let d = data();
    let reason = match &d.applied.watch_reconnect {
        kubecortex_core::WatchReconnectEffect::Unsupported { reason } => reason.clone(),
        kubecortex_core::WatchReconnectEffect::Applied(_) => panic!("expected Unsupported"),
    };
    let h = open(Pane::Clusters, d);
    for label in ["5 s", "15 s", "60 s"] {
        assert!(disabled(&h, label), "{label}");
    }
    assert!(shown(&h, &reason[..20]));
}

#[test]
fn unticking_a_protected_context_asks_for_its_name_and_never_sends_an_off_change() {
    // provenance: derived from rule A11 ("Turning the production flag off needs the context name
    // typed and is recorded in Audit") and observed: design/mock/index.html `openProtOff`, read
    // 2026-11-30: "Turn off production for prod-payments?", "Type prod-payments to turn it off.",
    // a "Turn off production" button disabled until the name matches, and Cancel.
    let unticked = |typed: &str| {
        let mut d = data();
        d.settings.protected.insert("prod-payments".to_owned());
        let mut h = open(Pane::Clusters, d);
        assert!(!shown(&h, "Turn off production for"));
        h.get_by_label("prod-payments").click();
        h.run_steps(3);
        assert!(h.state().actions.is_empty(), "{:?}", h.state().actions);
        assert!(shown(&h, "Turn off production for prod-payments?"));
        assert!(shown(&h, "Type prod-payments to turn it off."));
        assert!(disabled(&h, "Turn off production"));
        h.get_by_role(egui::accesskit::Role::TextInput).focus();
        h.run_steps(2);
        h.get_by_role(egui::accesskit::Role::TextInput)
            .type_text(typed);
        h.run_steps(3);
        h
    };
    for near_miss in ["prod-payment", "Prod-Payments", "prod-payments "] {
        let h = unticked(near_miss);
        assert!(disabled(&h, "Turn off production"), "{near_miss:?}");
    }
    let mut h = unticked("prod-payments");
    assert!(!disabled(&h, "Turn off production"));
    h.get_by_label("Turn off production").click();
    h.run_steps(3);
    assert_eq!(
        h.state().actions,
        vec![Action::TurnOffProduction {
            context: "prod-payments".to_owned(),
            typed: "prod-payments".to_owned(),
        }]
    );
    assert!(
        !shown(&h, "Turn off production for"),
        "the confirmation closes"
    );
}

#[test]
fn cancelling_the_turn_off_sends_nothing_and_ticking_on_is_free() {
    // provenance: derived from rule A11: turning production on needs no name; Cancel changes
    // nothing (design/mock/index.html `openProtOff`, Cancel).
    let mut d = data();
    d.settings.protected.insert("prod-payments".to_owned());
    let mut h = open(Pane::Clusters, d);
    h.get_by_label("prod-payments").click();
    h.run_steps(3);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!shown(&h, "Turn off production for"));
    h.get_by_label("staging-eu").click();
    h.run_steps(3);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::Protect("staging-eu".to_owned()))]
    );
}

#[test]
fn reduce_motion_is_a_three_way_choice_and_follow_system_says_the_platform_reports_nothing() {
    // provenance: derived from owner decision 3 (docs/plans/wave-18.md): Follow system / Reduce /
    // Full motion, enabled buttons that send the change; on a platform that reports nothing the
    // hint says so (egui 0.36 and winit 0.30 report no motion setting, checked 2026-12-01).
    let mut h = open(Pane::Appearance, data());
    for label in ["Follow system", "Reduce", "Full motion"] {
        assert!(!disabled(&h, label), "{label}");
    }
    assert!(shown(&h, "is not reported to this app on this platform"));
    h.get_by_label("Reduce").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::ReduceMotion(
            kubecortex_core::ReduceMotion::Reduce
        ))]
    );
}
