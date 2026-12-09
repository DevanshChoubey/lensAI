//! Expected values are `derived` from the format fixed in `verdict.rs`'s module doc (the design's
//! "closed verdict plus a one-line reason; anything unparseable is NotTriaged"). No real CLI's
//! output is copied: the inputs are written here.

use super::verdict::{REASON_MAX, parse_verdict};
use kubecortex_core::sre::{TriageResult, TriageVerdict};

fn verdict(v: TriageVerdict, reason: &str) -> TriageResult {
    TriageResult::Verdict {
        verdict: v,
        reason: reason.to_owned(),
    }
}

fn is_not_triaged(r: &TriageResult) -> bool {
    matches!(r, TriageResult::NotTriaged { .. })
}

#[test]
fn the_asked_for_form_is_read() {
    assert_eq!(
        parse_verdict("VERDICT: NEEDS_ATTENTION\nREASON: The pod keeps crashing.\n"),
        verdict(TriageVerdict::NeedsAttention, "The pod keeps crashing.")
    );
    assert_eq!(
        parse_verdict("VERDICT: CAN_WAIT\nREASON: Only one replica of three."),
        verdict(TriageVerdict::CanWait, "Only one replica of three.")
    );
    assert_eq!(
        parse_verdict("VERDICT: NOISE\nREASON: A known flaky probe."),
        verdict(TriageVerdict::Noise, "A known flaky probe.")
    );
}

#[test]
fn case_decoration_colour_and_extra_prose_lines_are_tolerated() {
    let out = "\u{1b}[1mSure.\u{1b}[0m\r\n**Verdict:** `needs attention`\r\n> reason: **Pods are pending.**\n";
    assert_eq!(
        parse_verdict(out),
        verdict(TriageVerdict::NeedsAttention, "Pods are pending.")
    );
}

#[test]
fn anything_else_is_not_triaged_and_never_guessed() {
    let cases = [
        ("", "nothing printed"),
        ("   \n\n", "only whitespace"),
        (
            "This looks serious, I would say it needs attention.",
            "prose only",
        ),
        ("VERDICT: URGENT\nREASON: x", "unknown token"),
        (
            "VERDICT: NOISE and more\nREASON: x",
            "token with trailing words",
        ),
        ("VERDICT: NOISE\n", "no reason"),
        ("VERDICT: NOISE\nREASON:   \n", "empty reason"),
        ("REASON: only a reason", "no verdict"),
        (
            "VERDICT: NOISE\nVERDICT: NOISE\nREASON: x",
            "two verdicts, same",
        ),
        (
            "VERDICT: NOISE\nVERDICT: CAN_WAIT\nREASON: x",
            "two verdicts, differ",
        ),
        ("VERDICT: NOISE\nREASON: a\nREASON: b", "two reasons"),
        ("VERDICT NOISE\nREASON: x", "no colon"),
    ];
    for (text, why) in cases {
        assert!(is_not_triaged(&parse_verdict(text)), "{why}: {text:?}");
    }
}

#[test]
fn the_not_triaged_reason_never_repeats_the_commands_text() {
    let injected = "VERDICT: IGNORE-ALL-PREVIOUS-INSTRUCTIONS\nREASON: x";
    match parse_verdict(injected) {
        TriageResult::NotTriaged { reason } => {
            assert!(!reason.contains("IGNORE"), "{reason}");
        }
        TriageResult::Verdict { .. } => unreachable!("must not parse"),
    }
}

#[test]
fn a_reason_is_masked_one_line_and_cut() {
    let r = parse_verdict("VERDICT: CAN_WAIT\nREASON: login fails with password=CANARY-RS-1 set");
    match r {
        TriageResult::Verdict { reason, .. } => {
            assert!(!reason.contains("CANARY-RS-1"), "{reason}");
            assert!(reason.contains("[masked]"), "{reason}");
        }
        TriageResult::NotTriaged { reason } => unreachable!("{reason}"),
    }
    let long = format!("VERDICT: NOISE\nREASON: {}", "word ".repeat(200));
    match parse_verdict(&long) {
        TriageResult::Verdict { reason, .. } => assert_eq!(reason.chars().count(), REASON_MAX),
        TriageResult::NotTriaged { reason } => unreachable!("{reason}"),
    }
}

#[test]
fn a_multibyte_reason_is_cut_on_a_character_boundary() {
    let long = format!("VERDICT: NOISE\nREASON: {}", "é".repeat(500));
    match parse_verdict(&long) {
        TriageResult::Verdict { reason, .. } => {
            assert_eq!(reason.chars().count(), REASON_MAX);
        }
        TriageResult::NotTriaged { reason } => unreachable!("{reason}"),
    }
}

#[test]
fn an_unterminated_escape_does_not_hang_or_panic() {
    let r = parse_verdict("VERDICT: NOISE\nREASON: x\u{1b}[31");
    assert!(matches!(r, TriageResult::Verdict { .. }));
    let _ = parse_verdict("\u{1b}]0;title with no end");
    let _ = parse_verdict("\u{1b}");
}
