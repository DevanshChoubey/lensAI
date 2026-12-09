//! Triage now and Explain more on the issue page, with a fake `/bin/sh` triage command (the Custom
//! preset, a fixed `PATH`, a temp scratch folder); never a real AI CLI. Unix only.
//!
//! provenance: derived: mock NOTES SRE agent section (Explain more: "answers are kept under the
//! issue"; the running state with Stop, `srestopask` "Stopped: the command was ended and nothing
//! was kept") + docs/plans/wave-34.md (Triage now's verdict on the issue, labelled with the
//! command's name; typed errors as one compact line); counts: derived: hand count of the scripted
//! issue (`alpha` holds one kept answer, `echo` none).

use super::*;

// derived: docs/plans/wave-34.md (Triage now runs the command on the issue; the verdict is kept
// and labelled with the command's stored name, here "Custom command").
#[test]
fn triage_now_runs_and_its_verdict_appears() {
    let script = "echo 'VERDICT: NEEDS_ATTENTION'\necho 'REASON: it keeps crashing on start'";
    let mut w = world("w34i-triage", TriagePreset::Custom, Some(script), false);
    let h = &mut w.h;
    open(h, "echo");
    wait_until(h, "not triaged", |h| has_label(h, "Not triaged:"));
    assert!(shown(
        h,
        "The issue is real either way: it came from detectors that run no model."
    ));
    h.get_by_label("Triage now").click();
    wait_until(h, "the verdict", |h| {
        has_label(h, "Why it matters, says Custom command")
    });
    assert!(shown(h, "it keeps crashing on start"));
    assert!(shown(h, "Custom command's words, 08:00:00."));
    assert!(!shown(h, "Triage now"), "judged: no Triage now");
    let triage = book_issue(h, "echo").triage.unwrap();
    assert_eq!(triage.by, "Custom command");
}

// derived: mock NOTES (Explain more: ask a follow-up; answers are kept under the issue) + hand
// count (alpha held one answer, now two) + the engine's typed error for an empty question, shown
// as one compact line.
#[test]
fn explain_more_asks_and_keeps_the_answer() {
    let script = "echo 'Check the readiness probe first.'";
    let mut w = world("w34i-ask", TriagePreset::Custom, Some(script), false);
    let h = &mut w.h;
    open(h, "alpha");
    wait_until(h, "the hint", |h| {
        has_label(
            h,
            "Runs Custom command on this issue's masked brief and your question.",
        )
    });
    h.get_by_label("Ask").click();
    wait_until(h, "the empty question", |h| {
        has_label(h, "Ask did not run: type a question first.")
    });
    type_below(h, "Explain more", "Which probe fails?");
    // The list keys stay out of a text field: Down and Enter neither move nor shrink the page.
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    frames(h, 2);
    assert_eq!(running(h).screens.sre_open_issue(), Some(id_of("alpha")));
    assert!(running(h).screens.sre_expanded());
    h.get_by_label("Ask").click();
    wait_until(h, "the answer", |h| {
        has_label(h, "Check the readiness probe first.")
    });
    assert!(shown(h, "Which probe fails?"));
    assert_eq!(
        h.query_all_by_label(
            "Custom command's answer at 08:00:00. Kept on this issue and sent with it."
        )
        .count(),
        1
    );
    assert_eq!(book_issue(h, "alpha").explain.len(), 2);
    assert!(!shown(h, "Ask did not run"), "the old line went away");
}

// derived: mock `srestopask` (Stop ends the command; "Stopped: the command was ended and nothing
// was kept") + docs/plans/wave-34.md ("never offer to ask while another ask is running").
#[test]
fn stop_ends_the_run_and_keeps_nothing() {
    let mut w = world(
        "w34i-stop",
        TriagePreset::Custom,
        Some("exec /bin/sleep 30"),
        false,
    );
    let h = &mut w.h;
    open(h, "echo");
    wait_until(h, "Ask", |h| has_label(h, "Ask"));
    type_below(h, "Explain more", "Is it the image?");
    h.get_by_label("Ask").click();
    wait_until(h, "running", |h| {
        has_label(
            h,
            "Running Custom command on the brief and your question… 0 s",
        )
    });
    assert!(
        h.query_by_label("Ask").is_none(),
        "no second ask while one runs"
    );
    assert!(!shown(h, "Triage now"), "no triage while one runs");
    h.get_by_label("Stop").click();
    wait_until(h, "stopped", |h| !has_label(h, "Running Custom command"));
    wait_until(h, "the toast", |h| {
        toast_of(h) == "Stopped: the command was ended and nothing was kept"
    });
    assert_eq!(book_issue(h, "echo").explain.len(), 0);
    assert!(shown(h, "Triage now"), "offered again");
}

// derived: docs/plans/wave-34.md (typed errors as one compact line, never a banner): Claude Code
// is the setting but no `claude` is on the fixed PATH, so the engine refuses before running
// anything, in its own words.
#[test]
fn triage_now_with_no_program_says_why_in_one_line() {
    let mut w = world("w34i-noprog", TriagePreset::ClaudeCode, None, false);
    let h = &mut w.h;
    open(h, "echo");
    wait_until(h, "Triage now", |h| has_label(h, "Triage now"));
    h.get_by_label("Triage now").click();
    wait_until(h, "the line", |h| {
        has_label(
            h,
            "Triage now did not run: claude was not found on PATH; install it yourself, the app \
             never downloads one.",
        )
    });
    assert!(
        book_issue(h, "echo").triage.is_none(),
        "nothing ran, nothing kept"
    );
}
