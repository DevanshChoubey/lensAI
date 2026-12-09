//! The SRE agent screen through the whole app (Wave 34, slice A).
//!
//! provenance: words and layout are `derived: mock NOTES SRE agent section` (`design/mock/NOTES.md`
//! "SRE agent (2026-12-09)" and its nav table rows for SRE agent, Issue, `W` and Esc) and
//! `derived: docs/plans/wave-34.md`; counts are `derived: hand count of the scripted book` below,
//! never a copy of the screen's output. No real command can be found: the triage service gets a
//! `PATH` that names no directory, and nothing here runs a command.
//!
//! The scripted book (fictional, rule E7). On `staging-eu`, which is watched: `alpha` High, `bravo`
//! Medium and `charlie` Low judged Needs attention; `delta` Can wait; `noisy` Noise; `echo` with no
//! verdict; `xray` judged Needs attention and dismissed with the reason "single replica on
//! purpose". On `kind-dev`, which is not watched: `kilo` Needs attention. Hand count: 4 open issues
//! need attention (alpha, bravo, charlie, kilo), 1 can wait, 1 not triaged, 1 noise.

use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::app::tests_support::{frames, running, shown};
use crate::app::*;
use crate::screens::DetailTab;
use crate::screens::sre::fixture::{issue, judged};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::sre::detect::{Coverage, Detection, Outcome};
use kubecortex_api::sre::{IssueBook, Links, Run, TriageService};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::sre::{
    DetectorKind, IssueId, IssueState, Severity, TriageVerdict, WhatChanged,
};
use kubecortex_core::{Settings, TriagePreset};

type H = egui_kittest::Harness<'static, App>;

const STAGING: &str = "staging-eu";

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn book() -> Vec<kubecortex_core::sre::Issue> {
    let attention = TriageVerdict::NeedsAttention;
    let mut xray = judged(issue(STAGING, "xray", Severity::High, 400, 1), attention);
    xray.state = IssueState::Dismissed {
        at: crate::screens::sre::fixture::ago(60),
        reason: Some("single replica on purpose".to_owned()),
    };
    vec![
        judged(issue(STAGING, "alpha", Severity::High, 120, 2), attention),
        judged(issue(STAGING, "bravo", Severity::Medium, 60, 1), attention),
        judged(issue(STAGING, "charlie", Severity::Low, 30, 1), attention),
        judged(
            issue(STAGING, "delta", Severity::Medium, 90, 1),
            TriageVerdict::CanWait,
        ),
        judged(
            issue(STAGING, "noisy", Severity::Low, 45, 1),
            TriageVerdict::Noise,
        ),
        issue(STAGING, "echo", Severity::Medium, 20, 1),
        judged(issue("kind-dev", "kilo", Severity::Low, 200, 1), attention),
        xray,
    ]
}

/// The app over the demo fixture with no context open, triage set to Claude Code (off until
/// turned on) or not set, and a triage service that can find nothing.
fn app(preset: Option<TriagePreset>) -> H {
    let mut settings = Settings::default();
    settings.sre_triage.preset = preset;
    let triage = TriageService::new(
        Vec::new(),
        Some(std::ffi::OsString::from("/nonexistent/kubecortex-w34-path")),
        std::env::temp_dir().join("kubecortex-w34-unused"),
    );
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        sre_triage: Some(Arc::new(triage)),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 1000.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h
}

/// Puts the scripted book in the engine; with `on`, watches staging-eu and turns the agent on.
fn script(h: &mut H, on: bool) {
    let api = &running(h).api;
    api.with_sre_issues(|b| *b = IssueBook::from_parts(book(), Vec::new()));
    if on {
        api.sre_set_watched(&ctx(STAGING), true);
        api.sre_set_on(true);
    }
}

/// The agent on with the book, on the SRE agent screen (opened with its sidebar link).
fn on_screen() -> H {
    let mut h = app(Some(TriagePreset::ClaudeCode));
    script(&mut h, true);
    wait_until(&mut h, "the link", |h| has_label(h, "SRE agent"));
    h.get_by_label("SRE agent").click();
    wait_until(&mut h, "the list", |h| has_label(h, "Needs attention, 4"));
    h
}

/// The rows (by their titles) lying between the heading `from` and the heading `to`, or the end.
fn rows_under(h: &H, from: &str, to: Option<&str>) -> usize {
    let top = h.get_by_label(from).rect().bottom();
    let bottom = to.map_or(f32::INFINITY, |to| h.get_by_label(to).rect().top());
    h.query_all_by_label_contains("keeps restarting")
        .filter(|n| n.rect().top() >= top && n.rect().bottom() <= bottom)
        .count()
}

fn row(h: &H, subject: &str) -> egui::Rect {
    h.get_by_label_contains(&format!("{subject} keeps restarting, "))
        .rect()
}

/// A primary click at `pos`, pressed and released in one frame.
fn tap(h: &mut H, pos: egui::Pos2) {
    h.hover_at(pos);
    let event = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.input_mut().events.extend([event(true), event(false)]);
    h.step();
}

/// The row of `subject`, once it has stopped moving (the same wait as Wave 38's metrics `pick`),
/// so a click lands on it.
fn still_row(h: &mut H, subject: &str) -> egui::Rect {
    let mut last = row(h, subject);
    let mut still = 0;
    let started = std::time::Instant::now();
    while still < 20 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let now = row(h, subject);
        still = if now == last { still + 1 } else { 0 };
        last = now;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "the row of {subject} kept moving"
        );
    }
    last
}

fn click_row(h: &mut H, subject: &str) {
    h.get_by_label_contains(&format!("{subject} keeps restarting, "))
        .click();
    frames(h, 4);
}

// derived: mock NOTES nav table (`W` opens the SRE agent) + docs/plans/wave-34.md (the screen is
// cross-context; Off says "Off. Nothing is watched and nothing is triaged" over the off card).
#[test]
fn w_opens_the_sre_agent_with_no_context_open_and_off_says_so() {
    let mut h = app(None);
    h.key_press(egui::Key::W);
    wait_until(&mut h, "the off card", |h| {
        has_label(h, "The SRE agent is off")
    });
    assert_eq!(running(&mut h).shell.current(), NavItem::SreAgent);
    h.get_by_label("Off. Nothing is watched and nothing is triaged.");
    assert!(!shown(&h, "Pause"), "no Pause while off");
    // Settings > SRE agent exists since slice C (derived: the slice C brief and the mock's Off
    // card): the button is drawn and goes there, so it is not a button that does nothing (F7).
    h.get_by_label("Turn it on in Settings").click();
    wait_until(&mut h, "Settings > SRE agent", |h| {
        has_label(h, "Runs while the app is open.")
    });
}

// derived: docs/plans/wave-34.md ("Go to finds SRE agent"; the palette lists screens).
#[test]
fn the_palette_goes_to_the_sre_agent() {
    let mut h = app(None);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    frames(&mut h, 3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("SRE agent");
    frames(&mut h, 3);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the screen", |h| {
        has_label(h, "The SRE agent is off")
    });
    assert_eq!(running(&mut h).shell.current(), NavItem::SreAgent);
}

// derived: mock NOTES nav table: "W SRE agent (on the Logs screen W stays wrap)". With a pod's
// logs on show, W stays there.
#[test]
fn w_stays_with_the_logs_when_they_are_on_screen() {
    let mut h = app(None);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    running(&mut h).shell.go(NavItem::Pods);
    let pod = "checkout-api-7d9f8c6b5-2xkqp";
    wait_until(&mut h, "the pods", |h| shown(h, pod));
    running(&mut h).open_logs_of("checkout", pod);
    frames(&mut h, 4);
    let tab = running(&mut h).detail.as_ref().map(PodDetailScreen::tab);
    assert_eq!(tab, Some(DetailTab::Logs));
    h.key_press(egui::Key::W);
    frames(&mut h, 4);
    assert_eq!(running(&mut h).shell.current(), NavItem::Pods);
    let tab = running(&mut h).detail.as_ref().map(PodDetailScreen::tab);
    assert_eq!(tab, Some(DetailTab::Logs), "the logs stay on show");
}

// derived: hand count of the scripted book (4 open issues need attention, one of them on the
// unwatched kind-dev) + docs/plans/wave-34.md (the badge is `sre_needs_attention`, the same
// predicate as the list's first group, tested equal). Each heading's number equals the rows drawn
// under it. The Not triaged heading says why (mock `SRE_NT`): Claude Code is chosen and
// "Triage automatically" is off, and echo holds no triage record.
#[test]
fn the_badge_and_each_group_heading_count_the_rows_drawn() {
    let h = on_screen();
    h.get_by_label("4 issues need attention");
    let not_triaged = "Not triaged, 1 \u{b7} triage automatically is off";
    assert_eq!(rows_under(&h, "Needs attention, 4", Some("Can wait, 1")), 4);
    assert_eq!(rows_under(&h, "Can wait, 1", Some(not_triaged)), 1);
    assert_eq!(rows_under(&h, not_triaged, None), 1);
    // Severity first, then newest: alpha (High), bravo (Medium), charlie and kilo (Low; charlie
    // is newer).
    let order: Vec<f32> = ["alpha", "bravo", "charlie", "kilo"]
        .iter()
        .map(|s| row(&h, s).top())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert!(
        shown(&h, "kind-dev, shop · 1 finding"),
        "the unwatched context's row"
    );
    assert!(shown(&h, "staging-eu, shop · 2 findings"));
}

// derived: mock NOTES SRE agent section ("Noise is hidden behind 'Show N hidden as noise'") +
// hand count (1 noise issue): N equals the rows the noise group shows when expanded.
#[test]
fn show_hidden_noise_names_the_rows_it_shows() {
    let mut h = on_screen();
    assert!(!shown(&h, "Noise, 1"));
    h.get_by_label("Show 1 hidden as noise").click();
    wait_until(&mut h, "the noise group", |h| has_label(h, "Noise, 1"));
    assert_eq!(rows_under(&h, "Noise, 1", None), 1);
    h.get_by_label("Hide the issues triaged as noise").click();
    wait_until(&mut h, "noise hidden", |h| !has_label(h, "Noise, 1"));
}

// derived: mock NOTES SRE agent section (filters: context, verdict, Open, Cleared, Dismissed;
// Dismissed shows the user's reason) + hand count (one issue dismissed).
#[test]
fn the_verdict_and_dismissed_filters_show_their_rows() {
    let mut h = on_screen();
    h.get_by_label("Can wait").click();
    wait_until(&mut h, "only can wait", |h| {
        !has_label(h, "Needs attention, 4")
    });
    assert!(shown(&h, "Can wait, 1"));
    assert!(!shown(&h, "alpha keeps restarting"));
    h.get_by_label("Dismissed").click();
    wait_until(&mut h, "the dismissed row", |h| {
        shown(h, "Dismissed by you at 07:59:00: single replica on purpose")
    });
    assert!(!shown(&h, "delta keeps restarting"));
}

// derived: mock NOTES nav table: "A row opens the issue in the right pane; double click or Enter
// opens the page"; "Esc: overlay, then the expanded page back to list and pane, then the pane".
// Opening a new issue takes its "new" away (docs/plans/wave-34.md: `sre_mark_seen` when opened).
#[test]
fn a_click_opens_the_pane_enter_the_page_and_esc_steps_back() {
    let mut h = on_screen();
    assert!(shown(&h, "alpha keeps restarting, High, new"));
    click_row(&mut h, "alpha");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close issue"));
    assert!(shown(&h, "First seen"));
    wait_until(&mut h, "seen", |h| {
        !shown(h, "alpha keeps restarting, High, new")
    });
    assert!(!running(&mut h).screens.sre_expanded());
    h.key_press(egui::Key::Enter);
    frames(&mut h, 3);
    assert!(running(&mut h).screens.sre_expanded());
    wait_until(&mut h, "the page's keys", |h| {
        has_label(h, "Back to issues")
    });
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(!running(&mut h).screens.sre_expanded());
    assert!(shown(&h, "Close issue"), "back to list and pane");
    h.key_press(egui::Key::Escape);
    wait_until(&mut h, "the pane closed", |h| !has_label(h, "Close issue"));
}

// derived: mock NOTES nav table (double click opens the page) and the Issue row ("Open issue" from
// elsewhere opens the page; Esc goes back to the list).
#[test]
fn a_double_click_or_open_issue_shows_the_page() {
    let mut h = on_screen();
    // The pane narrows the list (its lines wrap, the tabs go on a second row and the row moves
    // down): open it, wait for the row to stop moving, then double click the row where it stays.
    click_row(&mut h, "bravo");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close issue"));
    let at = still_row(&mut h, "bravo");
    // Frames are 250 ms apart in the harness: widen the double click window, as the Helm screen's
    // test does, and let the earlier clicks age out.
    h.run_steps(16);
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 1.0);
    tap(&mut h, at.center());
    h.step();
    tap(&mut h, at.center());
    frames(&mut h, 4);
    assert!(running(&mut h).screens.sre_expanded());
    h.key_press(egui::Key::Escape);
    frames(&mut h, 2);
    h.key_press(egui::Key::Escape);
    wait_until(&mut h, "closed", |h| !has_label(h, "Close issue"));
    // From anywhere: the app selects the screen and shows the issue as the page.
    running(&mut h).go(NavItem::Namespaces);
    frames(&mut h, 2);
    let id = IssueId::new(
        &ctx(STAGING),
        kubecortex_core::sre::GroupKind::Owner,
        "delta",
    );
    h.state_mut().open_sre_issue(&id);
    frames(&mut h, 3);
    assert_eq!(running(&mut h).shell.current(), NavItem::SreAgent);
    assert!(running(&mut h).screens.sre_expanded());
    wait_until(&mut h, "the page", |h| shown(h, "delta keeps restarting"));
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(!running(&mut h).screens.sre_expanded());
    assert!(
        shown(&h, "Close issue"),
        "back to the list, the issue beside it"
    );
}

// derived: docs/plans/wave-34.md item 1 (the status sentences) + the mock's `sreHeader` (Pause
// while running, Resume while paused) and `sreTriageLine` ("Triage automatically is off" when
// issues are Not triaged; not set says so). Times: the test clock stands at the fixture epoch,
// 08:00:00 UTC (500 000 h after 1970-01-01, 20 833 days and 8 hours).
#[test]
fn the_status_line_follows_on_pause_and_resume() {
    let mut h = on_screen();
    h.get_by_label("On, watching staging-eu. No detection pass has finished in this run.");
    assert!(shown(&h, "Triage automatically is off."));
    h.get_by_label("Pause").click();
    wait_until(&mut h, "paused", |h| {
        has_label(
            h,
            "Paused by you at 08:00:00. Nothing below is current; it is what the agent saw then.",
        )
    });
    assert!(
        shown(&h, "4 issues need attention; paused by you at 08:00:00"),
        "the sidebar's amber reason"
    );
    assert!(!shown(&h, "Triage automatically is off."), "only while on");
    h.get_by_label("Resume").click();
    wait_until(&mut h, "on again", |h| {
        has_label(
            h,
            "On, watching staging-eu. No detection pass has finished in this run.",
        )
    });
}

// derived: mock `sreTriageLine` (not set: "No triage command set. Issues are found and grouped,
// not ranked") and `sreAmber` (not set is amber).
#[test]
fn no_triage_command_is_one_compact_line_and_amber() {
    let mut h = app(None);
    script(&mut h, true);
    wait_until(&mut h, "the badge", |h| {
        has_label(h, "4 issues need attention; no triage command set")
    });
    h.get_by_label("SRE agent").click();
    wait_until(&mut h, "the triage line", |h| {
        has_label(
            h,
            "No triage command set. Issues are found and grouped, not ranked.",
        )
    });
}

// derived: docs/plans/wave-34.md item 1 and 5 (coverage only from a recorded pass, with the
// engine's 25 detectors (Wave 37 added the APIService one to the 24 of Wave 32), not the mock's 21) + mock NOTES ("Why not 21" opens the reasons). Three
// of the 25 detectors are scripted unsupported: 22 of 25. Esc closes the dialog before anything
// else (the pane stays open).
#[test]
fn a_recorded_pass_gives_coverage_and_why_not_lists_the_gaps() {
    let mut h = app(Some(TriagePreset::ClaudeCode));
    let unsupported = [
        DetectorKind::PvcNearFull,
        DetectorKind::EventSpike,
        DetectorKind::OperatorConditionFalse,
    ];
    let coverage = DetectorKind::ALL
        .iter()
        .map(|d| Coverage {
            detector: *d,
            outcome: if unsupported.contains(d) {
                Outcome::Unsupported {
                    reason: "no input in this fictional pass".to_owned(),
                }
            } else {
                Outcome::Ran {
                    unchecked: Vec::new(),
                }
            },
        })
        .collect();
    {
        let api = &running(&mut h).api;
        api.sre_set_watched(&ctx(STAGING), true);
        api.sre_set_on(true);
        let run = Run {
            context: ctx(STAGING),
            now: api.now(),
            findings: Vec::new(),
            links: Links::default(),
            not_run: std::collections::BTreeSet::new(),
            changes: WhatChanged::NothingInWindow,
        };
        api.sre_record_pass(
            &run,
            &Detection {
                findings: Vec::new(),
                coverage,
            },
        );
    }
    // The pass first, then the book: a pass runs the book's lifecycle.
    script(&mut h, false);
    h.key_press(egui::Key::W);
    wait_until(&mut h, "coverage", |h| {
        shown(h, "Coverage: 22 of 25 detectors run")
    });
    assert!(shown(
        &h,
        "Running, watching staging-eu. Last pass 08:00:00."
    ));
    click_row(&mut h, "alpha");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close issue"));
    h.get_by_label("Why not 25").click();
    let gap = "staging-eu: Event spike did not run: no input in this fictional pass";
    wait_until(&mut h, "the dialog", |h| shown(h, gap));
    h.key_press(egui::Key::Escape);
    wait_until(&mut h, "the dialog closed", |h| !shown(h, gap));
    assert!(shown(&h, "Close issue"), "Esc closed the dialog only");
}

// derived: mock NOTES nav table (`W` is a Go key; keys never fire while a text field has focus,
// the keymap's rule for single letters): a "w" typed into Go to's field is text.
#[test]
fn w_typed_into_a_field_is_text() {
    let mut h = app(None);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    frames(&mut h, 3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("w");
    frames(&mut h, 3);
    assert_ne!(running(&mut h).shell.current(), NavItem::SreAgent);
    assert!(running(&mut h).palette.is_open(), "Go to stays open");
    assert!(!shown(&h, "The SRE agent is off"));
}

// derived: mock NOTES SRE agent hints ("Rows ↑↓"): Down opens the first row in the pane, a second
// Down the next row, Up goes back. Order by hand from the book: alpha, bravo, charlie, kilo.
#[test]
fn the_arrows_move_the_open_row() {
    let mut h = on_screen();
    h.key_press(egui::Key::ArrowDown);
    wait_until(&mut h, "alpha open", |h| {
        has_label(h, "Close issue")
            && shown(h, "alpha keeps restarting, High, ")
            && selected(h, "alpha")
    });
    h.key_press(egui::Key::ArrowDown);
    wait_until(&mut h, "bravo open", |h| selected(h, "bravo"));
    h.key_press(egui::Key::ArrowUp);
    wait_until(&mut h, "alpha again", |h| selected(h, "alpha"));
}

/// Whether the row of `subject` is drawn selected (egui gives a selected button the toggled state).
fn selected(h: &H, subject: &str) -> bool {
    h.query_all_by_label_contains(&format!("{subject} keeps restarting, "))
        .any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
}

// derived: coordinator review of PR 75 (2026-12-10) + mock_issue_pane_r1: with the issue pane open
// the Open, Cleared and Dismissed tabs stay reachable (on a second row under the filters).
#[test]
fn the_tabs_stay_reachable_beside_the_open_pane() {
    let mut h = on_screen();
    click_row(&mut h, "bravo");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close issue"));
    let screen = h.ctx.content_rect();
    let cleared = h.get_by_label("Cleared").rect();
    assert!(
        screen.contains_rect(cleared),
        "Cleared is on screen, not scrolled away: {cleared:?} in {screen:?}"
    );
    let open = h.get_by_label("Open").rect();
    assert!(
        cleared.top() > open.bottom() - 1.0 || cleared.left() > open.right() - 1.0,
        "the tabs do not overlap one another"
    );
    h.get_by_label("Cleared").click();
    wait_until(&mut h, "the pane closed", |h| !has_label(h, "Close issue"));
}
