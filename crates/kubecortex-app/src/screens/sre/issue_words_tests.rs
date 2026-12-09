//! provenance: derived: mock NOTES SRE agent section (`design/mock/NOTES.md` "SRE agent
//! (2026-12-09)": sent "Waiting in the outbox; picked up by <client> at <time>", Live or Snapshot
//! with its time, Why it matters labelled with the command) and `design/mock/index.html`
//! `sreDetail`/`sreEvFresh`; derived: docs/plans/wave-34.md (the seven `ChannelPush` outcomes and
//! `None`, never "delivered"; the three What changed before sentences; the lookback is the
//! engine's, not the mock's 30). Times are hand derived: the fixture epoch is 08:00:00 UTC
//! (500 000 h after 1970-01-01, 20 833 days and 8 hours), so `ago(30)` is 07:59:30.

use super::*;
use crate::screens::sre::fixture::{ago, issue, judged, not_triaged};
use kubecortex_core::sre::{
    ChangeSource, PickedUp, ReadingUnit, ReadingValue, Severity, TriageVerdict,
};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind};

const Z: ClockZone = ClockZone::Utc;

fn report(status: TriageStatus) -> StatusReport {
    StatusReport {
        status,
        command: Some("Codex".to_owned()),
        last_triage: None,
        queued: 0,
    }
}

fn every_push() -> Vec<Option<ChannelPush>> {
    vec![
        None,
        Some(ChannelPush::Unsupported {
            reason: "this platform has no local sockets".to_owned(),
        }),
        Some(ChannelPush::Withheld {
            reason: "the app is locked".to_owned(),
        }),
        Some(ChannelPush::Off {
            reason: "no client has push on".to_owned(),
        }),
        Some(ChannelPush::NoSession),
        Some(ChannelPush::Queued),
        Some(ChannelPush::Written {
            client: "laptop-claude".to_owned(),
            at: ago(30),
        }),
        Some(ChannelPush::Failed {
            reason: "the bridge closed the connection".to_owned(),
        }),
    ]
}

#[test]
fn each_push_outcome_has_its_own_words_and_none_says_delivered() {
    let lines: Vec<String> = every_push()
        .iter()
        .map(|p| push_line(p.as_ref(), Z))
        .collect();
    let expected = [
        "Not pushed in this run: ask your AI tool for KubeCortex issues, or run its issue prompt \
         (in Claude Code, /kubecortex:issue).",
        "Push is not available here: this platform has no local sockets.",
        "Not pushed: the app is locked.",
        "Push is off: no client has push on.",
        "Push is on, but no session is connected; ask your AI tool for KubeCortex issues.",
        "Handed to a session; the write has not been seen yet.",
        "Written to laptop-claude's session connection at 07:59:30. Claude Code does not \
         acknowledge channel events, so this is not a confirmation that it arrived.",
        "The push failed: the bridge closed the connection.",
    ];
    assert_eq!(lines, expected);
    for line in &lines {
        assert!(!line.to_lowercase().contains("delivered"), "{line}");
    }
}

#[test]
fn sent_waits_until_a_client_picks_it_up() {
    let mut sent = SentMark {
        at: ago(30),
        picked_up: None,
        push: None,
    };
    assert_eq!(sent_chip(&sent), (Tone::Info, "In the outbox"));
    assert!(
        sent_line(&sent, Z).starts_with(
            "Sent at 07:59:30. Waiting in the outbox; no AI tool has picked it up yet."
        )
    );
    sent.picked_up = Some(PickedUp {
        client: "laptop-claude".to_owned(),
        at: ago(10),
    });
    assert_eq!(sent_chip(&sent), (Tone::Ok, "Picked up"));
    assert!(sent_line(&sent, Z).starts_with(
        "Sent at 07:59:30. Waiting in the outbox; picked up by the client \"laptop-claude\" at \
         07:59:50."
    ));
}

#[test]
fn the_summary_is_the_engines_own_words() {
    let i = issue("staging-eu", "alpha", Severity::High, 120, 2);
    assert_eq!(
        summary(&i, ago(0), Z),
        "2 findings from the same owner: Deployment alpha. First seen 07:58:00, 2m ago."
    );
}

#[test]
fn why_it_matters_wears_the_recorded_name_not_the_setting() {
    let i = judged(
        issue("staging-eu", "alpha", Severity::High, 120, 1),
        TriageVerdict::NeedsAttention,
    );
    // The setting says Codex; the record says Claude Code.
    let lines = why_lines(&i, &report(TriageStatus::Off), Z);
    assert_eq!(why_heading(&i), "Why it matters, says Claude Code");
    assert_eq!(lines[0], "fictional reason");
    assert!(lines[1].starts_with("Claude Code's words, 08:00:00."));
}

#[test]
fn not_triaged_says_the_records_reason_then_the_status() {
    let recorded = not_triaged(
        issue("staging-eu", "echo", Severity::Low, 20, 1),
        "hourly limit reached.",
    );
    assert_eq!(why_heading(&recorded), "Why it matters");
    let lines = why_lines(
        &recorded,
        &report(TriageStatus::LimitReached {
            next_slot: None,
            queued: 1,
        }),
        Z,
    );
    assert_eq!(
        lines[0],
        "Not triaged: hourly limit reached. Triage now asks again; over the limit it waits for \
         the next free run."
    );
    assert_eq!(
        lines[1],
        "The issue is real either way: it came from detectors that run no model."
    );
    let never = issue("staging-eu", "echo", Severity::Low, 20, 1);
    let lines = why_lines(&never, &report(TriageStatus::NotSet), Z);
    assert_eq!(
        lines[0],
        "Not triaged: no triage command set. Choose a triage command in Settings > SRE agent to \
         rank issues."
    );
}

#[test]
fn readings_and_freshness() {
    let reading = |value, unit| Reading {
        what: "restarts".to_owned(),
        value,
        unit,
    };
    assert_eq!(
        reading_text(&reading(ReadingValue::Int(7), ReadingUnit::Count), Z),
        "restarts: 7"
    );
    assert_eq!(
        reading_text(&reading(ReadingValue::Int(40), ReadingUnit::Seconds), Z),
        "restarts: 40 s"
    );
    assert_eq!(
        reading_text(&reading(ReadingValue::Time(ago(30)), ReadingUnit::None), Z),
        "restarts: 07:59:30"
    );
    let mut f = issue("staging-eu", "alpha", Severity::High, 120, 1).findings[0].clone();
    f.checked_at = ago(30);
    assert_eq!(
        freshness(&f, false, Z),
        (Tone::Ok, "Live, read 07:59:30".to_owned())
    );
    assert_eq!(
        freshness(&f, true, Z),
        (Tone::Idle, "Read 07:59:30, not refreshed".to_owned())
    );
    f.freshness = Freshness::Snapshot { at: ago(60) };
    assert_eq!(
        freshness(&f, false, Z),
        (Tone::Idle, "Snapshot 07:59:00".to_owned())
    );
    f.freshness = Freshness::Stale { since: ago(90) };
    assert_eq!(
        freshness(&f, false, Z),
        (Tone::Warn, "Stale since 07:58:30".to_owned())
    );
    assert_eq!(finding_title(&f), "Crash loop · Pod alpha-0");
}

#[test]
fn what_changed_before_has_three_different_sentences() {
    let mut i = issue("staging-eu", "alpha", Severity::High, 120, 1);
    let nothing = changes(&i, Some("15 minutes"), Z);
    assert_eq!(nothing.rows.len(), 0);
    assert_eq!(
        nothing.sentence,
        "Nothing changed on the cited objects in the 15 minutes before 07:58:00: no rollout, \
         Helm revision, sync or spec change."
    );
    i.changes = WhatChanged::NotRecorded {
        reason: "no change source is read yet".to_owned(),
    };
    let unknown = changes(&i, Some("15 minutes"), Z);
    assert_eq!(
        unknown.sentence,
        "Not recorded: no change source is read yet. This is not the same as nothing having \
         changed."
    );
    i.changes = WhatChanged::Recorded(vec![ChangeEvent {
        source: ChangeSource::Rollout,
        subject: ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: ResourceKind::Deployment,
            name: "alpha".to_owned(),
        },
        name: String::new(),
        revision: Some("15".to_owned()),
        at: ago(150),
    }]);
    let recorded = changes(&i, Some("15 minutes"), Z);
    assert_eq!(
        recorded.rows,
        vec![(
            "07:57:30".to_owned(),
            "Rollout Deployment alpha".to_owned(),
            Some("revision 15".to_owned())
        )]
    );
    assert!(
        recorded
            .sentence
            .contains("in the 15 minutes before 07:58:00")
    );
    assert_ne!(recorded.sentence, nothing.sentence);
    assert_ne!(unknown.sentence, nothing.sentence);
}

#[test]
fn a_protected_context_note_says_whether_mcp_sees_it() {
    let hidden = context_note("prod-payments", true, false).unwrap_or_default();
    assert!(hidden.starts_with("prod-payments is protected."));
    assert!(hidden.contains("is not ticked under MCP server > Contexts"));
    let shown = context_note("prod-payments", true, true).unwrap_or_default();
    assert!(shown.ends_with("It is ticked under MCP server > Contexts."));
    assert_eq!(context_note("staging-eu", false, true), None);
}
