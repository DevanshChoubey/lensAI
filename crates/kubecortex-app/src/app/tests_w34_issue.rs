//! The SRE agent's issue pane and page through the whole app (Wave 34, slice B).
//!
//! provenance: words and layout are `derived: mock NOTES SRE agent section` (`design/mock/NOTES.md`
//! "SRE agent (2026-12-09)", `design/mock/index.html` `sreDetail` and its actions) and `derived:
//! docs/plans/wave-34.md` (the seven push outcomes and `None`, never "delivered"; the engine's
//! lookback, not the mock's 30; the label from `Triage.by`); counts are `derived: hand count of the
//! scripted issue`, never a copy of the screen's output.
//!
//! The scripted issue (fictional, rule E7): `alpha` on `staging-eu`, namespace `shop`, High, first
//! seen 120 s before the clock's zero (08:00:00 UTC, so 07:58:00), three crash-loop findings on
//! pods `alpha-0`, `alpha-1`, `alpha-2`: the first Live with the readings restarts 7 and last exit
//! Error, the second a Snapshot taken at 07:59:00, the third Stale since 07:58:30; judged Needs
//! attention by "Claude Code" at 08:00:00 with the reason "fictional reason"; nothing changed in
//! the window; one kept answer. `echo` is the same with one finding and no triage record.
//!
//! No real AI CLI runs: commands that run are `/bin/sh` scripts written into a temp dir and set as
//! the Custom command, with a fixed `PATH`. The MCP server's socket is in the temp dir.

use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::app::tests_support::{frames, running, shown};
use crate::app::tests_w26::{Dir, local_in};
use crate::app::*;
use crate::screens::sre::fixture::{ago, issue, judged};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::sre::{IssueBook, TriageService};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::sre::{
    ChangeEvent, ChangeSource, ChannelPush, ExplainAnswer, GroupKind, Issue, IssueId, IssueState,
    PickedUp, Reading, ReadingUnit, ReadingValue, SentMark, Severity, SnoozeFor, TriageVerdict,
    WhatChanged,
};
use kubecortex_core::{Freshness, ObjectRef, ResourceKind, Settings, TriagePreset};

type H = egui_kittest::Harness<'static, App>;

const STAGING: &str = "staging-eu";

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn id_of(subject: &str) -> IssueId {
    IssueId::new(&ctx(STAGING), GroupKind::Owner, subject)
}

fn alpha() -> Issue {
    let mut i = judged(
        issue(STAGING, "alpha", Severity::High, 120, 3),
        TriageVerdict::NeedsAttention,
    );
    i.findings[0].readings = vec![
        Reading {
            what: "restarts".to_owned(),
            value: ReadingValue::Int(7),
            unit: ReadingUnit::Count,
        },
        Reading {
            what: "last exit".to_owned(),
            value: ReadingValue::Text("Error".to_owned()),
            unit: ReadingUnit::None,
        },
    ];
    i.findings[1].freshness = Freshness::Snapshot { at: ago(60) };
    i.findings[2].freshness = Freshness::Stale { since: ago(90) };
    i.explain = vec![ExplainAnswer {
        question: "Is the probe too strict?".to_owned(),
        text: "The brief cannot tell; the probe and the exit code are the first things to check."
            .to_owned(),
        by: "Claude Code".to_owned(),
        at: ago(20),
    }];
    i
}

fn echo() -> Issue {
    issue(STAGING, "echo", Severity::Medium, 20, 1)
}

/// The app and the temp dir that holds its MCP socket and triage script.
struct World {
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "only the unix-only tests read the temp dir")
    )]
    dir: Dir,
    h: H,
}

/// The app with the agent on, watching staging-eu, `issues` in the book, the MCP socket and the
/// triage scratch folder in a temp dir, triage set to `preset` (a Custom script when `script` is
/// given), and `protected` contexts.
fn world(tag: &str, preset: TriagePreset, script: Option<&str>, protected: bool) -> World {
    let dir = Dir::new(tag);
    let mut settings = Settings::default();
    settings.sre_triage.preset = Some(preset);
    if let Some(body) = script {
        let path = dir.bin().join("fake-triage.sh");
        std::fs::write(&path, format!("/bin/cat > /dev/null\n{body}\n")).unwrap();
        settings.sre_triage.preset = Some(TriagePreset::Custom);
        settings.sre_triage.custom_command =
            vec!["/bin/sh".to_owned(), path.to_string_lossy().into_owned()];
        settings.sre_triage.timeout_secs = 20;
    }
    let scratch = dir.bin().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let triage = TriageService::new(
        Vec::new(),
        Some(std::ffi::OsString::from(
            "/nonexistent/kubecortex-w34-issue",
        )),
        scratch,
    );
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
    let mut h = harness_over(app, egui::vec2(1440.0, 1800.0));
    running(&mut h)
        .api
        .set_local_terminal(local_in(dir.bin().parent().unwrap()));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    let api = &running(&mut h).api;
    api.sre_set_watched(&ctx(STAGING), true);
    api.sre_set_on(true);
    put(&mut h, vec![alpha(), echo()]);
    World { dir, h }
}

/// Replaces the book's issues.
fn put(h: &mut H, issues: Vec<Issue>) {
    running(h)
        .api
        .with_sre_issues(|b| *b = IssueBook::from_parts(issues, Vec::new()));
}

/// Opens `subject` as the page ("Open issue") and waits for its Summary.
fn open(h: &mut H, subject: &str) {
    h.state_mut().open_sre_issue(&id_of(subject));
    wait_until(h, "the issue", |h| has_label(h, "Summary"));
}

fn book_issue(h: &mut H, subject: &str) -> Issue {
    running(h).api.sre_issue(&id_of(subject)).unwrap()
}

fn toast(h: &mut H) -> String {
    toast_of(h)
}

fn toast_of(h: &H) -> String {
    match &h.state().mode {
        Mode::Running(r) => r.confirm.toast_text().unwrap_or_default().to_owned(),
        Mode::Unavailable(_) => String::new(),
    }
}

/// Every text on screen: each node's label, or its value (egui puts a label's words there).
fn texts(h: &H) -> Vec<String> {
    h.query_all_by_label_contains("")
        .filter_map(|n| {
            let node = n.accesskit_node();
            node.label().or_else(|| node.value())
        })
        .collect()
}

/// No text on screen says "delivered", in any case; `present` must be among the texts read, so
/// the scan is known to see the sentences.
fn never_delivered(h: &H, present: &str) {
    let all = texts(h);
    assert!(
        all.iter().any(|t| t.contains(present)),
        "the scan sees {present:?}"
    );
    for text in all {
        assert!(
            !text.to_lowercase().contains("delivered"),
            "the screen says {text}"
        );
    }
}

/// Clicks the text field lying nearest below the label `under`, then types `text` into it.
fn type_below(h: &mut H, under: &str, text: &str) {
    let top = h.get_by_label_contains(under).rect().bottom();
    let field = |h: &H| {
        h.query_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .chain(h.query_all_by_role(egui::accesskit::Role::TextInput))
            .filter(|n| n.rect().top() >= top)
            .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .map(|n| n.rect())
    };
    let rect = field(h).expect("a text field below");
    tap(h, rect.center());
    frames(h, 2);
    h.input_mut()
        .events
        .push(egui::Event::Text(text.to_owned()));
    frames(h, 2);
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

/// The button named `name` lying below the label `under` and reaching into its column (the pane
/// and a dialog may share a name; the pane's button can lie below the dialog's first line but to
/// the left of the dialog).
fn press_below(h: &mut H, under: &str, name: &str) {
    let label = h.get_by_label_contains(under).rect();
    h.get_all_by_label(name)
        .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .filter(|n| n.rect().top() >= label.top() && n.rect().right() > label.left())
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap_or_else(|| panic!("no {name} below {under}"))
        .click();
    frames(h, 2);
}

// derived: mock NOTES SRE agent section (Summary; Why it matters labelled "Claude Code says";
// Evidence with Live or Snapshot and its time; What changed before; Explain more; What the AI tool
// gets) + docs/plans/wave-34.md (Summary in the engine's words; the lookback is the engine's 15
// minutes) + hand count of the scripted issue (3 findings, 3 evidence rows).
#[test]
fn each_section_says_what_the_engine_holds() {
    let mut w = world("w34i-sections", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the extras", |h| has_label(h, "What the AI tool gets"));
    let expect = [
        "3 findings from the same owner: Deployment alpha. First seen 07:58:00, 2m ago.",
        "Why it matters, says Claude Code",
        "fictional reason",
        "Claude Code's words, 08:00:00. It read the masked brief only; the readings below are \
         KubeCortex AI's, not its.",
        "Evidence (3)",
        "Crash loop · Pod alpha-0",
        "restarts: 7 · last exit: Error",
        "Live, read 08:00:00",
        "Snapshot 07:59:00",
        "Stale since 07:58:30",
        "Nothing changed on the cited objects in the 15 minutes before 07:58:00: no rollout, Helm \
         revision, sync or spec change.",
        "Values of env vars, Secrets and ConfigMaps are never shown here or sent.",
        "Is the probe too strict?",
        "Claude Code's answer at 07:59:40. Kept on this issue and sent with it.",
        "Runs Claude Code on this issue's masked brief and your question.",
        "The MCP server is not running. Send to AI starts it, then puts this issue in its outbox.",
    ];
    for text in expect {
        assert!(shown(h, text), "missing: {text}");
    }
    let rows = h.query_all_by_label_contains(" · Pod alpha-").count();
    assert_eq!(rows, 3, "Evidence (3) heads three rows");
    assert!(!shown(h, "Triage now"), "judged: no Triage now");
    assert!(shown(h, "Send to AI"));
    h.get_by_label("What the AI tool gets").click();
    wait_until(h, "the brief", |h| has_label(h, "KubeCortex issue: alpha"));
    assert!(shown(
        h,
        "Never Secret values, ConfigMap values, env var values, Helm values or tokens."
    ));
    assert!(!shown(h, "log lines"), "no collector sends log lines");
    // Paused: nothing is refreshed, whatever a finding last said.
    running(h).api.sre_pause();
    wait_until(h, "paused chips", |h| {
        h.query_all_by_label("Read 08:00:00, not refreshed").count() == 3
    });
}

// derived: docs/plans/wave-34.md ("What changed before (Recorded, NothingInWindow, NotRecorded:
// three different sentences)").
#[test]
fn what_changed_before_has_three_sentences() {
    let mut w = world("w34i-changes", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "nothing", |h| {
        has_label(h, "Nothing changed on the cited objects in the 15 minutes")
    });
    let mut i = alpha();
    i.changes = WhatChanged::NotRecorded {
        reason: "no change source is read in this fictional run".to_owned(),
    };
    put(h, vec![i.clone(), echo()]);
    wait_until(h, "not recorded", |h| {
        has_label(
            h,
            "Not recorded: no change source is read in this fictional run. This is not the same \
             as nothing having changed.",
        )
    });
    i.changes = WhatChanged::Recorded(vec![ChangeEvent {
        source: ChangeSource::HelmRevision,
        subject: ObjectRef {
            context: ctx(STAGING),
            namespace: Some("shop".to_owned()),
            kind: ResourceKind::Deployment,
            name: "alpha".to_owned(),
        },
        name: "alpha-chart".to_owned(),
        revision: Some("15".to_owned()),
        at: ago(150),
    }]);
    put(h, vec![i, echo()]);
    wait_until(h, "recorded", |h| has_label(h, "Helm revision alpha-chart"));
    assert!(shown(h, "07:57:30"));
    assert!(shown(h, "revision 15"));
    assert!(shown(
        h,
        "Rollouts, Helm revisions, Argo CD and Flux syncs and spec changes to the cited objects \
         in the 15 minutes before 07:58:00."
    ));
    assert!(!shown(h, "Nothing changed on the cited objects"));
}

/// Every push outcome and none, each with the words the plan gives it.
fn push_cases() -> Vec<(Option<ChannelPush>, &'static str)> {
    let reason = |r: &str| r.to_owned();
    vec![
        (
            None,
            "Not pushed in this run: ask your AI tool for KubeCortex issues, or run its issue \
             prompt (in Claude Code, /kubecortex:issue).",
        ),
        (
            Some(ChannelPush::Unsupported {
                reason: reason("this platform has no local sockets"),
            }),
            "Push is not available here: this platform has no local sockets.",
        ),
        (
            Some(ChannelPush::Withheld {
                reason: reason("the app is locked"),
            }),
            "Not pushed: the app is locked.",
        ),
        (
            Some(ChannelPush::Off {
                reason: reason("no client has push on"),
            }),
            "Push is off: no client has push on.",
        ),
        (
            Some(ChannelPush::NoSession),
            "Push is on, but no session is connected; ask your AI tool for KubeCortex issues.",
        ),
        (
            Some(ChannelPush::Queued),
            "Handed to a session; the write has not been seen yet.",
        ),
        (
            Some(ChannelPush::Written {
                client: "laptop-claude".to_owned(),
                at: ago(25),
            }),
            "Written to laptop-claude's session connection at 07:59:35. Claude Code does not \
             acknowledge channel events, so this is not a confirmation that it arrived.",
        ),
        (
            Some(ChannelPush::Failed {
                reason: reason("the bridge closed the connection"),
            }),
            "The push failed: the bridge closed the connection.",
        ),
    ]
}

// derived: docs/plans/wave-34.md (sent: "Waiting in the outbox", then "picked up by <client> at
// <time>"; the push outcome over all seven `ChannelPush` variants and `None`, never "delivered")
// + mock NOTES (the "In the outbox" chip, then "Picked up" only once a client read it).
#[test]
fn sent_says_waiting_then_picked_up_and_each_push_outcome_in_words() {
    let mut w = world("w34i-push", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the extras", |h| has_label(h, "What the AI tool gets"));
    h.get_by_label("What the AI tool gets").click();
    let cases = push_cases();
    assert_eq!(cases.len(), 8, "seven outcomes and none");
    for (push, words) in cases {
        let mut i = alpha();
        i.sent = Some(SentMark {
            at: ago(30),
            picked_up: None,
            push,
        });
        put(h, vec![i, echo()]);
        wait_until(h, words, |h| has_label(h, words));
        assert!(shown(
            h,
            "Sent at 07:59:30. Waiting in the outbox; no AI tool has picked it up yet."
        ));
        assert!(h.query_by_label("In the outbox").is_some());
        assert!(h.query_by_label("Picked up").is_none());
        assert!(shown(h, "Send again"));
        never_delivered(h, words);
    }
    let mut i = alpha();
    i.sent = Some(SentMark {
        at: ago(30),
        picked_up: Some(PickedUp {
            client: "laptop-claude".to_owned(),
            at: ago(10),
        }),
        push: None,
    });
    put(h, vec![i, echo()]);
    wait_until(h, "picked up", |h| {
        has_label(
            h,
            "Sent at 07:59:30. Waiting in the outbox; picked up by the client \"laptop-claude\" \
             at 07:59:50.",
        )
    });
    assert!(h.query_by_label("Picked up").is_some());
    assert!(h.query_by_label("In the outbox").is_none());
    never_delivered(h, "picked up by the client \"laptop-claude\"");
}

// derived: mock `sresend` (Send to AI starts the MCP server when it is off: "MCP server started.
// Sent: the issue is in the outbox for your AI tool") + the task's status bar seam (the app
// records that the agent started it). The socket is in the temp dir.
#[cfg(unix)]
#[test]
fn send_to_ai_starts_the_mcp_server_when_it_is_off() {
    let mut w = world("w34i-send", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the hint", |h| {
        has_label(h, "The MCP server is not running.")
    });
    h.get_by_label("Send to AI").click();
    wait_until(h, "sent", |h| {
        has_label(
            h,
            "Sent at 08:00:00. Waiting in the outbox; no AI tool has picked it up yet.",
        )
    });
    assert!(matches!(
        running(h).api.mcp_indicator(),
        kubecortex_core::McpIndicator::Listening { .. }
    ));
    assert!(running(h).ai.mcp_started_by_agent.is_some());
    let socket = running(h).api.mcp_socket();
    let temp = w.dir.bin().parent().unwrap().to_owned();
    assert!(
        socket.starts_with(&temp),
        "{} is in the temp dir",
        socket.display()
    );
    assert!(book_issue(h, "alpha").sent.is_some());
    assert_eq!(
        toast(h),
        "MCP server started. Sent: the issue is in the outbox for your AI tool"
    );
    assert!(shown(h, "Send again"));
    // Sending again with the server up starts nothing; the flag stays the agent's.
    h.get_by_label("Send again").click();
    wait_until(h, "sent again", |h| {
        toast_of(h) == "Sent: the issue is in the outbox for your AI tool"
    });
    // Stop clears it.
    let now = running(h).clock.now();
    running(h).stop_mcp(now);
    assert!(running(h).ai.mcp_started_by_agent.is_none());
    drop(w.dir);
}

// derived: mock `sredismiss`/`sredismissgo` (a reason, optional, kept with the issue; the pane
// closes; "Dismissed. Find it under Dismissed") + docs/plans/wave-34.md (`sre_dismiss`).
#[test]
fn dismiss_asks_for_a_reason_and_keeps_it() {
    let mut w = world("w34i-dismiss", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    h.get_by_label("Dismiss").click();
    wait_until(h, "the dialog", |h| has_label(h, "Dismiss this issue?"));
    frames(h, 2);
    assert!(shown(
        h,
        "alpha keeps restarting. It moves to Dismissed and stays there while its findings hold"
    ));
    type_below(
        h,
        "Reason, optional, kept with the issue",
        "known flaky test pod",
    );
    press_below(h, "Reason, optional, kept with the issue", "Dismiss");
    wait_until(h, "closed", |h| !has_label(h, "Dismiss this issue?"));
    assert!(
        matches!(
            book_issue(h, "alpha").state,
            IssueState::Dismissed { reason: Some(ref r), .. } if r == "known flaky test pod"
        ),
        "{:?}",
        book_issue(h, "alpha").state
    );
    assert_eq!(toast(h), "Dismissed. Find it under Dismissed");
    wait_until(h, "the pane closed", |h| !has_label(h, "Summary"));
    // Opened again, a dismissed issue says so and offers only what works.
    open(h, "alpha");
    wait_until(h, "the state line", |h| {
        has_label(h, "Dismissed at 08:00:00: \"known flaky test pod\".")
    });
    assert!(!shown(h, "Send to AI"));
    assert!(h.query_by_label("Snooze").is_none());
    assert!(shown(h, "Mute this kind here"));
}

// derived: mock `sresnooze` (menu: 1 hour, 1 day, with the time each ends) + the engine
// (`SnoozeFor::duration`: 1 hour from 08:00:00 is 09:00:00).
#[test]
fn snooze_for_an_hour() {
    let mut w = world("w34i-snooze", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    h.get_by_label("Snooze").click();
    wait_until(h, "the menu", |h| has_label(h, "1 hour, until 09:00:00"));
    assert!(shown(h, "1 day, until 08:00:00 tomorrow"));
    h.get_by_label("1 hour, until 09:00:00").click();
    wait_until(h, "snoozed", |h| has_label(h, "Snoozed until 09:00:00;"));
    let until = kubecortex_api::fixture_epoch() + SnoozeFor::Hour.duration();
    assert_eq!(book_issue(h, "alpha").state, IssueState::Snoozed { until });
    assert_eq!(toast(h), "Snoozed until 09:00:00");
    assert!(!shown(h, "Send to AI"), "only open issues are sent");
    assert!(shown(h, "Dismiss"));
}

// derived: mock `sremute`/`sremutego` (Detector and Where, the rule removable in Settings > SRE
// agent > Mute rules, other detectors still report) + `Api::sre_mute_rule` (owner scope).
#[test]
fn mute_shows_the_rule_and_adds_it() {
    let mut w = world("w34i-mute", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the extras", |h| has_label(h, "What the AI tool gets"));
    h.get_by_label("Mute this kind here").click();
    wait_until(h, "the dialog", |h| has_label(h, "Mute this kind here?"));
    // The modal is sized on its first frame and placed on the next: click where it settled.
    frames(h, 2);
    assert!(shown(h, "Crash loop"));
    assert!(shown(h, "staging-eu / shop / Deployment alpha"));
    assert!(shown(h, "Other detectors still report there"));
    h.get_by_label("Mute").click();
    wait_until(h, "closed", |h| !has_label(h, "Mute this kind here?"));
    let mutes = running(h).api.sre_mutes();
    assert_eq!(mutes.len(), 1);
    assert_eq!(
        mutes[0].scope,
        kubecortex_core::sre::MuteScope::Owner("Deployment alpha".to_owned())
    );
    assert_eq!(
        toast(h),
        "Muted. Remove the rule in Settings > SRE agent > Mute rules"
    );
    wait_until(h, "the pane closed", |h| !has_label(h, "Summary"));
}

// derived: docs/plans/wave-34.md ("Why it matters is the triage command's reason, shown with the
// name stored on the triage record, never the current setting"): the setting says Codex.
#[test]
fn the_label_comes_from_the_record_not_the_setting() {
    let mut w = world("w34i-label", TriagePreset::Codex, None, false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the heading", |h| {
        has_label(h, "Why it matters, says Claude Code")
    });
    assert!(shown(
        h,
        "Runs Codex on this issue's masked brief and your question."
    ));
    assert!(!shown(h, "says Codex"));
}

// derived: mock `prodNote` (a protected context: same actions, a proposal becomes a pull request
// draft, and whether the context is exposed over MCP), worded to `mcp/issues.rs` (an unexposed
// context's issues are not listed to clients).
#[test]
fn a_protected_context_says_so_and_whether_mcp_sees_it() {
    let mut w = world("w34i-prod", TriagePreset::ClaudeCode, None, true);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the note", |h| has_label(h, "staging-eu is protected."));
    assert!(shown(h, "is not ticked under MCP server > Contexts"));
    assert!(shown(h, "Send to AI"), "the actions are the same");
    running(h).api.mcp_set_exposed(&ctx(STAGING), true);
    wait_until(h, "exposed", |h| {
        has_label(h, "It is ticked under MCP server > Contexts.")
    });
}

#[cfg(unix)]
#[path = "tests_w34_issue_runs.rs"]
mod runs;
