//! Settings > SRE agent through the whole app (Wave 34, slice C), and the SRE screen's ways there.
//!
//! provenance: words and rows are `derived: mock NOTES SRE agent section` (`design/mock/NOTES.md`
//! "SRE agent (2026-12-09)", `design/mock/index.html` `srePane` and the actions `sreonoff`,
//! `sreauto`, `srecmd`, `sretest`, `sreunmute`); the engine's differences are `derived:
//! docs/plans/wave-34.md` (no live collector; `timeout_secs`, not "60 s"; thresholds read only; no
//! "Send log lines"); what each preset can see is `derived: owner decision 2026-12-09 recorded in
//! the design doc` (`TriagePreset::sees`). Expected figures come from the engine's own tables
//! (`Api::sre_thresholds`, `SreTriageSettings::RUNS_PER_HOUR`), never from the screen.
//!
//! No real AI CLI is found or run: the triage service gets a fixed `PATH` holding two fake
//! executables named `claude` and `codex` (small scripts, never run), and Test runs a `/bin/sh`
//! script set as the Custom command. The MCP server's socket is in the temp dir.

use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::app::tests_support::{frames, running, shown};
use crate::app::tests_w26::{Dir, local_in};
use crate::app::*;
use crate::screens::settings::Pane;
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::sre::TriageService;
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::sre::{DetectorKind, MuteRule, MuteScope};
#[cfg(unix)]
use kubecortex_core::{McpIndicator, SettingValue};
use kubecortex_core::{Settings, TriagePreset};

pub(super) type H = egui_kittest::Harness<'static, App>;

pub(super) const STAGING: &str = "staging-eu";

pub(super) fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// The app and the temp dir holding its socket, its fake PATH and its scripts.
pub(super) struct World {
    pub(super) dir: Dir,
    pub(super) h: H,
}

/// Writes an executable file (mode 755). The fake `claude` and `codex` are never run.
#[cfg(unix)]
fn fake_program(path: &std::path::Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The app over the demo fixtures, the dock's terminals (and so the MCP socket) in the temp dir,
/// the triage service on a fixed `PATH` (`dir/path`, with fake `claude` and `codex` on unix),
/// `settings` as the settings document and `protected` contexts.
pub(super) fn world(tag: &str, settings: Settings, protected: bool) -> World {
    let dir = Dir::new(tag);
    let path_dir = dir.bin().join("path");
    std::fs::create_dir_all(&path_dir).unwrap();
    #[cfg(unix)]
    for program in ["claude", "codex"] {
        fake_program(&path_dir.join(program), "#!/bin/sh\nexit 3\n");
    }
    let scratch = dir.bin().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let triage = TriageService::new(Vec::new(), Some(path_dir.into_os_string()), scratch);
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        sre_triage: Some(Arc::new(triage)),
        ..Services::default()
    };
    let mut app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([ctx(STAGING)]);
    }
    let mut h = harness_over(app, egui::vec2(1440.0, 2600.0));
    running(&mut h)
        .api
        .set_local_terminal(local_in(dir.bin().parent().unwrap()));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    World { dir, h }
}

/// Opens Settings > SRE agent and waits for its first row.
pub(super) fn open_pane(h: &mut H) {
    running(h).open_sre_settings();
    wait_until(h, "the SRE agent pane", |h| {
        has_label(h, "Runs while the app is open.")
    });
}

#[cfg(unix)]
/// Writes a `/bin/sh` triage script printing `body` into the temp dir; the Custom command that
/// runs it.
pub(super) fn script(dir: &Dir, name: &str, body: &str) -> Vec<String> {
    let path = dir.bin().join(name);
    std::fs::write(&path, format!("/bin/cat > /dev/null\n{body}\n")).unwrap();
    vec!["/bin/sh".to_owned(), path.to_string_lossy().into_owned()]
}

/// Settings with Claude Code chosen and a 20 s run limit.
pub(super) fn claude_settings() -> Settings {
    let mut s = Settings::default();
    s.sre_triage.preset = Some(TriagePreset::ClaudeCode);
    s.sre_triage.timeout_secs = 20;
    s
}

#[expect(
    clippy::float_arithmetic,
    reason = "distances between widgets in points"
)]
/// Clicks the button named `name` whose top lies nearest the top of the label holding `anchor`
/// (a row's control sits level with the row's name).
pub(super) fn press_level(h: &mut H, anchor: &str, name: &str) {
    let y = h.get_by_label_contains(anchor).rect().top();
    h.get_all_by_label(name)
        .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .min_by(|a, b| {
            (a.rect().top() - y)
                .abs()
                .total_cmp(&(b.rect().top() - y).abs())
        })
        .unwrap_or_else(|| panic!("no {name} near {anchor}"))
        .click();
    frames(h, 2);
}

#[expect(clippy::float_arithmetic, reason = "a margin in points")]
/// Focuses the text field nearest below the label `under`, selects what it holds and types
/// `text`, then presses Enter (which commits the field).
pub(super) fn type_into(h: &mut H, under: &str, text: &str) {
    let top = h.get_by_label_contains(under).rect().top() - 4.0;
    let rect = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .filter(|n| n.rect().top() >= top)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .map(|n| n.rect())
        .expect("a text field");
    h.hover_at(rect.center());
    let click = |pressed| egui::Event::PointerButton {
        pos: rect.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut().events.extend([click(true), click(false)]);
    frames(h, 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    frames(h, 1);
    h.input_mut()
        .events
        .push(egui::Event::Text(text.to_owned()));
    frames(h, 1);
    h.key_press(egui::Key::Enter);
    frames(h, 2);
}

#[cfg(unix)]
/// Clicks the button whose name ends with `word` (a settings button carries its icon first).
pub(super) fn press_ending(h: &mut H, word: &str) {
    h.get_all_by_label_contains(word)
        .find(|n| {
            n.accesskit_node().role() == egui::accesskit::Role::Button
                && n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.ends_with(word))
        })
        .unwrap_or_else(|| panic!("no button ending {word}"))
        .click();
    frames(h, 2);
}

/// Clicks Test.
#[cfg(unix)]
fn press_test(h: &mut H) {
    press_ending(h, "  Test");
}

pub(super) fn toast_of(h: &H) -> String {
    match &h.state().mode {
        Mode::Running(r) => r.confirm.toast_text().unwrap_or_default().to_owned(),
        Mode::Unavailable(_) => String::new(),
    }
}

/// The engine, read from a waiting closure.
pub(super) fn api_of(h: &H) -> &kubecortex_api::Api {
    match &h.state().mode {
        Mode::Running(r) => &r.api,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

pub(super) fn triage_settings(h: &mut H) -> kubecortex_core::SreTriageSettings {
    running(h).api.settings_store().settings().sre_triage
}

// derived: mock NOTES SRE agent section (the rows: SRE agent, Watched contexts "None until you
// pick. Only these are read in the background.", Triage command, Triage automatically "Off until
// you turn it on.", Triage runs per hour, Detector thresholds, Mute rules, Your AI tool with
// "Connect your AI tool") + docs/plans/wave-34.md (no collector line; "each stops after" the
// settings' timeout, 20 here, not 60; thresholds read only under "What this version uses"; no Send
// log lines; no Check again).
#[test]
fn the_pane_draws_each_row_with_the_engines_values() {
    let mut w = world("w34s-rows", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    for text in [
        "Watched contexts",
        "None until you pick. Only these are read in the background.",
        "Reading these contexts in the background is not built yet; the issues list shows what \
         has been recorded.",
        "Triage command",
        "Triage automatically",
        "Off until you turn it on.",
        "Off. Nothing is sent until you press Triage now or Ask on an issue. New issues stay Not \
         triaged.",
        "Triage runs per hour",
        "One runs at a time; each stops after 20 s.",
        "Detector thresholds",
        "What this version uses",
        "Mute rules",
        "No mute rules. Every detector reports everywhere it runs.",
        "Sent issues wait in the MCP server's outbox for any AI tool you connect.",
        "Connect your AI tool",
    ] {
        assert!(shown(h, text), "missing: {text}");
    }
    // Said only where turning the agent on does start the server (Unix sockets only).
    assert_eq!(
        shown(
            h,
            "Turning it on also starts the MCP server, so Send to AI has an outbox."
        ),
        cfg!(unix)
    );
    for absent in [
        "Send log lines",
        "Check again",
        "each stops after 60 s",
        "signed out",
    ] {
        assert!(!shown(h, absent), "drawn: {absent}");
    }
    // The chip is the slice A status word: Off.
    assert!(
        h.query_all_by_label("Off").count() >= 2,
        "the chip and the segments"
    );
    // The thresholds: one row per engine row, each with its value on the same line.
    let rows = running(h).api.sre_thresholds();
    assert_ne!(rows.len(), 0);
    for (what, value) in &rows {
        let names: Vec<_> = h.query_all_by_label(what).collect();
        assert_eq!(names.len(), 1, "{what}");
        let y = names[0].rect().center().y;
        assert!(
            h.query_all_by_label(value)
                .any(|n| near(n.rect().center().y, y)),
            "{what}: {value}"
        );
    }
    // Read only: no text field but the runs-per-hour and the Custom command's.
    let fields = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .count();
    assert_eq!(fields, 2, "runs per hour and the Custom command");
}

// derived: mock NOTES ("listed only when found on PATH"; Custom always) + owner decision
// 2026-12-09 (each preset's `sees` words under it) + the engine's preset table (the not-offered
// sentence names the program).
#[cfg(unix)]
#[test]
fn the_presets_offered_are_those_found_on_path_each_with_what_it_can_see() {
    let mut w = world("w34s-presets", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    assert_eq!(
        running(h).api.sre_triage_presets(),
        vec![
            TriagePreset::ClaudeCode,
            TriagePreset::Codex,
            TriagePreset::Custom
        ]
    );
    for preset in [
        TriagePreset::ClaudeCode,
        TriagePreset::Codex,
        TriagePreset::Custom,
    ] {
        assert_eq!(
            h.query_all_by_label(preset.label()).count(),
            1,
            "{preset:?}"
        );
        assert!(shown(h, preset.sees()), "{preset:?}");
    }
    for absent in [TriagePreset::Gemini, TriagePreset::Ollama] {
        assert_eq!(
            h.query_all_by_label(absent.label()).count(),
            0,
            "{absent:?}"
        );
        assert!(!shown(h, absent.sees()), "{absent:?}");
    }
    assert!(shown(
        h,
        "Gemini CLI is not offered: gemini is not on PATH. Local model via ollama is not offered: \
         ollama is not on PATH."
    ));
    assert!(shown(h, "claude -p --tools \"\""));
    assert!(shown(h, "codex exec --sandbox read-only"));
    assert!(shown(
        h,
        "runs with your home folder, so the command's own sign-in works"
    ));
    assert!(shown(
        h,
        "never KUBECONFIG, any other KUBE variable or MCP settings"
    ));
    h.get_by_label("Codex").click();
    wait_until(h, "Codex chosen", |h| {
        api_of(h).settings_store().settings().sre_triage.preset == Some(TriagePreset::Codex)
    });
}

// derived: mock action `sreonoff` ("the MCP server started with it"; off: "the MCP server keeps
// running until you stop it") + the slice C brief (On starts the server through
// `start_mcp_for_agent`; Off leaves it running) + mock state `mcp=auto`, reworded to the engine:
// "Started with the SRE agent at hh:mm:ss; it keeps running until you stop it or quit."
#[cfg(unix)]
#[test]
fn turning_it_on_starts_the_mcp_server_and_off_leaves_it_running() {
    let mut w = world("w34s-onoff", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    press_level(h, "Runs while the app is open.", "On");
    wait_until(h, "the agent on", |h| {
        has_label(h, "The MCP server started with the SRE agent at 08:00:00.")
    });
    let socket = match running(h).api.mcp_indicator() {
        McpIndicator::Listening { socket, .. } => socket,
        McpIndicator::Off | McpIndicator::Failed { .. } => panic!("not listening"),
    };
    assert!(
        socket.starts_with(w.dir.bin().parent().unwrap()),
        "{socket:?}"
    );
    assert_eq!(running(h).api.sre_status().run, kubecortex_api::SreRun::On);
    assert_eq!(
        toast_of(h),
        "SRE agent on; the MCP server started with it, so Send to AI has an outbox"
    );
    // The chip says On, not Running: no pass is recorded.
    assert!(shown(h, "On, but no context is watched."));
    assert!(h.query_by_label("Running").is_none());
    // The status bar's chip says who started it.
    let view = running(h).mcp_view();
    assert_eq!(
        crate::shell::mcp_indicator::status_tip(&view),
        "The MCP server is running on this machine. No client is connected. Started with the SRE \
         agent at 08:00:00; it keeps running until you stop it or quit."
    );
    // Off: the agent stops, the server does not.
    press_level(h, "Runs while the app is open.", "Off");
    wait_until(h, "the agent off", |h| {
        toast_of(h)
            == "SRE agent off: nothing is watched; the MCP server keeps running until you stop it"
    });
    assert_eq!(running(h).api.sre_status().run, kubecortex_api::SreRun::Off);
    assert!(matches!(
        running(h).api.mcp_indicator(),
        McpIndicator::Listening { .. }
    ));
    // The server card under MCP server says the same.
    running(h).open_mcp_settings();
    wait_until(h, "the server card", |h| {
        has_label(
            h,
            "Started with the SRE agent at 08:00:00; it keeps running until you stop it or quit.",
        )
    });
    running(h).api.mcp_stop();
}

// derived: mock NOTES (watched contexts: none until picked; protected badge) + docs/plans/wave-34.md
// (the mock's "signed out" is not drawn: the engine does not know it).
#[test]
fn watched_ticks_go_to_the_engine_and_protected_contexts_say_so() {
    let mut w = world("w34s-watch", claude_settings(), true);
    let h = &mut w.h;
    open_pane(h);
    assert_eq!(running(h).api.sre_status().watched, Vec::<ContextId>::new());
    wait_until(h, "the ticks", |h| has_label(h, "Watch staging-eu"));
    assert!(shown(h, "protected"));
    h.get_by_label("Watch staging-eu").click();
    wait_until(h, "watched", |h| {
        api_of(h).sre_status().watched == vec![ctx(STAGING)]
    });
    h.get_by_label("Watch staging-eu").click();
    wait_until(h, "not watched", |h| {
        api_of(h).sre_status().watched.is_empty()
    });
    assert!(!shown(h, "signed out"));
}

// derived: mock NOTES (Custom command: a text field; "Split at spaces and run without a shell" is
// the engine's `custom_command`, a program and arguments, run without a shell).
#[test]
fn the_custom_command_is_saved_split_at_spaces() {
    let mut w = world("w34s-custom", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    assert!(shown(h, "Split at spaces and run without a shell"));
    let path = w.dir.bin().join("example-triage.sh");
    let typed = format!("/bin/sh  {}", path.display());
    type_into(h, "Command", &typed);
    wait_until(h, "saved", |h| {
        api_of(h).settings_store().settings().sre_triage.preset == Some(TriagePreset::Custom)
    });
    assert_eq!(
        triage_settings(h).custom_command,
        vec!["/bin/sh".to_owned(), path.to_string_lossy().into_owned()]
    );
}

// derived: mock NOTES (Test runs it once on a fixed sample brief; the card says what came back and
// "Nothing from your clusters was sent"; failing says what went wrong) + the slice C brief (no
// command set: "choose one").
#[cfg(unix)]
#[test]
fn test_shows_what_the_command_printed_or_why_it_did_not_run() {
    let mut w = world("w34s-test", Settings::default(), false);
    let h = &mut w.h;
    open_pane(h);
    press_test(h);
    wait_until(h, "not set", |h| {
        has_label(
            h,
            "Choose a triage command first, then Test runs it on a sample brief.",
        )
    });
    let ok = script(
        &w.dir,
        "ok.sh",
        "echo 'VERDICT: CAN_WAIT'\necho 'REASON: a fictional sample answer'",
    );
    running(h)
        .api
        .settings_store()
        .update(|s| {
            s.sre_triage.preset = Some(TriagePreset::Custom);
            s.sre_triage.custom_command = ok;
            s.sre_triage.timeout_secs = 20;
        })
        .unwrap();
    frames(h, 2);
    press_test(h);
    wait_until(h, "the answer", |h| has_label(h, "Custom command answered"));
    assert!(shown(h, "Worked"));
    assert!(shown(
        h,
        "It read the fixed sample brief and printed: VERDICT: CAN_WAIT"
    ));
    assert!(shown(
        h,
        &format!(
            "KubeCortex AI reads it as the verdict {}, reason \"a fictional sample answer\".",
            kubecortex_core::sre::TriageVerdict::CanWait.label()
        )
    ));
    assert!(shown(
        h,
        "Nothing from your clusters was sent. Checked 08:00:00."
    ));
    let bad = script(&w.dir, "bad.sh", "echo 'not signed in' >&2\nexit 1");
    running(h)
        .api
        .settings_store()
        .update(|s| s.sre_triage.custom_command = bad)
        .unwrap();
    frames(h, 2);
    press_test(h);
    wait_until(h, "the failure", |h| {
        has_label(h, "Custom command did not run to the end")
    });
    assert!(shown(h, "Did not work"));
    assert!(shown(
        h,
        "KubeCortex AI did not change anything and nothing from your clusters was sent."
    ));
    assert!(shown(h, "Test again"));
}

// derived: mock action `sreauto` and its text ("sends its masked brief to <command> without
// asking, and the brief goes to the service behind <command>, under your own plan").
#[test]
fn triage_automatically_goes_to_the_engine_and_says_who_gets_the_brief() {
    let mut w = world("w34s-auto", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    assert!(!running(h).api.sre_status().triage_automatic);
    press_level(h, "Off until you turn it on.", "On");
    wait_until(h, "on", |h| {
        has_label(
            h,
            "On. For each new or worsened issue, KubeCortex AI sends its masked brief to Claude \
             Code without asking, and the brief goes to the service behind Claude Code, under \
             your own plan.",
        )
    });
    assert!(running(h).api.sre_status().triage_automatic);
    press_level(h, "Off until you turn it on.", "Off");
    wait_until(h, "off", |h| has_label(h, "Off. Nothing is sent"));
    assert!(!running(h).api.sre_status().triage_automatic);
}

// derived: SreTriageSettings::RUNS_PER_HOUR (1 to 600); an invalid figure is one compact line and
// is not saved.
#[test]
fn runs_per_hour_saves_a_valid_figure_and_refuses_another() {
    let mut w = world("w34s-runs", claude_settings(), false);
    let h = &mut w.h;
    open_pane(h);
    assert_eq!(triage_settings(h).runs_per_hour, 20);
    type_into(h, "Triage runs per hour", "0");
    wait_until(h, "refused", |h| {
        has_label(h, "Not saved: enter a whole number from 1 to 600.")
    });
    assert_eq!(triage_settings(h).runs_per_hour, 20);
    type_into(h, "Triage runs per hour", "45");
    wait_until(h, "saved", |h| {
        !has_label(h, "Not saved: enter a whole number")
    });
    assert_eq!(triage_settings(h).runs_per_hour, 45);
}

// derived: mock action `sreunmute` ("Mute rule removed: this detector reports here again"), worded
// to the engine (`Api::sre_unmute`).
#[test]
fn remove_takes_a_mute_rule_out_of_the_engine() {
    let mut w = world("w34s-mute", claude_settings(), false);
    let h = &mut w.h;
    let rule = MuteRule {
        context: ctx(STAGING),
        detector: DetectorKind::CrashLoop,
        scope: MuteScope::Namespace("shop".to_owned()),
    };
    running(h).api.sre_mute(rule);
    open_pane(h);
    assert!(shown(h, "staging-eu / namespace shop"));
    assert!(shown(h, DetectorKind::CrashLoop.label()));
    h.get_by_label("Remove").click();
    wait_until(h, "removed", |h| has_label(h, "No mute rules."));
    assert_eq!(running(h).api.sre_mutes(), Vec::<MuteRule>::new());
    assert_eq!(
        toast_of(h),
        "Mute rule removed: this detector reports there again"
    );
}

// derived: mock action `sresettings` (the issues list's Settings opens Settings > SRE agent) and
// the Off card, the triage line's Settings and Why it matters, which point there.
#[test]
fn the_sre_screen_opens_its_settings_from_the_header_the_off_card_and_the_triage_line() {
    let mut w = world("w34s-links", Settings::default(), false);
    let h = &mut w.h;
    running(h).go(crate::shell::NavItem::SreAgent);
    wait_until(h, "the off card", |h| {
        has_label(h, "Turn it on in Settings")
    });
    h.get_by_label("Turn it on in Settings").click();
    wait_until(h, "the pane", |h| {
        has_label(h, "Runs while the app is open.")
    });
    let pane = |h: &mut H| {
        running(h)
            .w7
            .settings
            .as_ref()
            .map(crate::screens::settings::SettingsScreen::pane)
    };
    assert_eq!(pane(h), Some(Pane::SreAgent));
    running(h).close_settings();
    running(h).api.sre_set_on(true);
    running(h).api.sre_set_watched(&ctx(STAGING), true);
    running(h).go(crate::shell::NavItem::SreAgent);
    wait_until(h, "the triage line", |h| {
        has_label(h, "No triage command set.")
    });
    press_level(h, "No triage command set.", "Settings");
    wait_until(h, "the pane again", |h| {
        has_label(h, "Runs while the app is open.")
    });
    assert_eq!(pane(h), Some(Pane::SreAgent));
    running(h).close_settings();
    running(h).go(crate::shell::NavItem::SreAgent);
    wait_until(h, "the header", |h| has_label(h, "Pause"));
    let header = h.get_by_label("Pause").rect().top();
    h.get_all_by_label("Settings")
        .find(|n| near(n.rect().top(), header))
        .expect("Settings in the header")
        .click();
    wait_until(h, "the pane a third time", |h| {
        has_label(h, "Runs while the app is open.")
    });
}

// derived: the slice C brief ("the 'Choose a command' ... actions in ... Why-it-matters, now that
// the pane exists") + mock action `sretriage` with no command set ("choose one in Settings > SRE
// agent").
#[test]
fn why_it_matters_offers_choose_a_command_when_none_is_set() {
    use kubecortex_core::sre::Severity;
    let mut w = world("w34s-choose", Settings::default(), false);
    let h = &mut w.h;
    let issue = crate::screens::sre::fixture::issue(STAGING, "echo", Severity::Medium, 20, 1);
    let id = issue.id.clone();
    let api = &running(h).api;
    api.sre_set_watched(&ctx(STAGING), true);
    api.sre_set_on(true);
    api.with_sre_issues(|b| {
        *b = kubecortex_api::sre::IssueBook::from_parts(vec![issue], Vec::new());
    });
    h.state_mut().open_sre_issue(&id);
    wait_until(h, "Why it matters", |h| has_label(h, "Choose a command"));
    assert!(shown(h, "Not triaged: no triage command set."));
    h.get_by_label("Choose a command").click();
    wait_until(h, "the pane", |h| {
        has_label(h, "Runs while the app is open.")
    });
    assert_eq!(
        running(h)
            .w7
            .settings
            .as_ref()
            .map(crate::screens::settings::SettingsScreen::pane),
        Some(Pane::SreAgent)
    );
}

/// The nodes drawn in the settings body that pass its 764 point column (`.set-body` max width),
/// measured from the left of the row holding `anchor`. Above the status bar only.
#[expect(clippy::float_arithmetic, reason = "widths in points")]
pub(super) fn past_the_column(h: &H, anchor: &str) -> Vec<String> {
    let start = h.get_by_label_contains(anchor).rect();
    let right = start.left() + 764.0 + 1.0;
    h.query_all_by_label_contains("")
        .filter(|n| {
            let r = n.rect();
            r.left() >= start.left() - 1.0 && r.top() >= start.top() - 40.0 && r.bottom() < 2540.0
        })
        .filter(|n| n.rect().right() > right)
        .map(|n| {
            let node = n.accesskit_node();
            format!(
                "{:?} right {} > {right}",
                node.label().or_else(|| node.value()).unwrap_or_default(),
                n.rect().right()
            )
        })
        .collect()
}

// derived: mock CSS `.set-body` (the pane's column is at most 764 points wide; every row's words
// wrap inside it, never widen it).
#[test]
fn nothing_on_the_pane_runs_past_its_column() {
    let mut w = world("w34s-width", claude_settings(), true);
    let h = &mut w.h;
    running(h).api.sre_mute(MuteRule {
        context: ctx(STAGING),
        detector: DetectorKind::CrashLoop,
        scope: MuteScope::Owner("a-fictional-owner-with-a-rather-long-name".to_owned()),
    });
    open_pane(h);
    frames(h, 3);
    let over = past_the_column(h, "Runs while the app is open.");
    assert!(over.is_empty(), "{over:#?}");
}

#[path = "tests_w34_connect.rs"]
mod connect;

/// Whether two heights lie within 6 points of each other.
#[expect(
    clippy::float_arithmetic,
    reason = "a distance between widgets in points"
)]
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 6.0
}
