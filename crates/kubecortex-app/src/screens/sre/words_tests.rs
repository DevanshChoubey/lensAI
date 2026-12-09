//! provenance: derived: `docs/plans/wave-34.md` item 1 (the status sentences: "Off", "On,
//! watching A, B. No detection pass has finished in this run", "Running, watching A, B. Last pass
//! hh:mm:ss", "Paused by you at hh:mm:ss. Nothing below is current"), item 5 (`next_slot` is
//! `None` until the engine knows: no invented time) and `design/mock/index.html` `sreTriageLine`
//! (off, not set, limit, failed; Details) and `sreAmber` (paused, not set, limit, failed; not
//! off). Times are hand derived: the fixture epoch is 500 000 h after 1970-01-01 00:00 UTC, a
//! whole number of days (500 000 / 24 = 20 833 d 8 h), so it is 08:00:00 UTC; 30 s before it is
//! 07:59:30.

use super::*;
use crate::screens::sre::fixture::ago;
use kubecortex_api::{CoverageGap, SreCoverage};
use kubecortex_core::sre::DetectorKind;

fn status(run: SreRun, watched: &[&str]) -> SreAgentStatus {
    SreAgentStatus {
        run,
        watched: watched.iter().map(|w| ContextId((*w).to_owned())).collect(),
        triage_automatic: false,
        last_pass: None,
        coverage: None,
        store_notes: Vec::new(),
    }
}

fn report(status: TriageStatus) -> StatusReport {
    StatusReport {
        status,
        command: Some("Claude Code".to_owned()),
        last_triage: None,
        queued: 0,
    }
}

const UTC: ClockZone = ClockZone::Utc;

#[test]
fn the_status_line_says_off_paused_on_and_running_as_the_plan_words_them() {
    let on = report(TriageStatus::On);
    let off = status_line(&status(SreRun::Off, &[]), &on, UTC);
    assert_eq!(
        off.full(),
        "Off. Nothing is watched and nothing is triaged."
    );
    let paused = status_line(&status(SreRun::Paused { at: ago(30) }, &["a"]), &on, UTC);
    assert_eq!(
        paused.full(),
        "Paused by you at 07:59:30. Nothing below is current; it is what the agent saw then."
    );
    let waiting = status_line(&status(SreRun::On, &["staging-eu", "kind-dev"]), &on, UTC);
    assert_eq!(
        waiting.full(),
        "On, watching staging-eu, kind-dev. No detection pass has finished in this run."
    );
    assert_eq!(waiting.kind, LineKind::Snapshot, "not live without a pass");
    let mut ran = status(SreRun::On, &["staging-eu"]);
    ran.last_pass = Some(ago(30));
    let triaged = StatusReport {
        last_triage: Some((ago(0), "Claude Code".to_owned())),
        ..report(TriageStatus::On)
    };
    let running = status_line(&ran, &triaged, UTC);
    assert_eq!(
        running.full(),
        "Running, watching staging-eu. Last pass 07:59:30. Last triage 08:00:00 by Claude Code."
    );
    assert_eq!(running.kind, LineKind::Live);
    let none = status_line(&status(SreRun::On, &[]), &on, UTC);
    assert_eq!(none.full(), "On, but no context is watched.");
}

#[test]
fn coverage_uses_the_engines_numbers() {
    let mut cov = SreCoverage {
        ran: 21,
        of: 24,
        gaps: vec![CoverageGap {
            context: ContextId("staging-eu".to_owned()),
            detector: DetectorKind::CrashLoop,
            reason: "metrics server missing".to_owned(),
            partial: false,
        }],
        waiting: Vec::new(),
    };
    assert_eq!(
        coverage(&cov),
        (
            "Coverage: 21 of 24 detectors run".to_owned(),
            Some("Why not 24".to_owned())
        )
    );
    cov.ran = 24;
    cov.gaps.clear();
    assert_eq!(coverage(&cov).1, None, "nothing to explain");
}

#[test]
fn the_triage_line_appears_only_when_triage_cannot_run_and_the_agent_is_on() {
    let on = status(SreRun::On, &["a"]);
    assert_eq!(triage_line(&on, &report(TriageStatus::On), true), None);
    assert_eq!(
        triage_line(&on, &report(TriageStatus::Off), false),
        None,
        "off is worth a line only when an issue is Not triaged"
    );
    let off = triage_line(&on, &report(TriageStatus::Off), true).expect("a line");
    assert_eq!(off.0.lead, "Triage automatically is off.");
    let unset = triage_line(&on, &report(TriageStatus::NotSet), false).expect("a line");
    assert_eq!(
        unset.0.full(),
        "No triage command set. Issues are found and grouped, not ranked."
    );
    let limit = TriageStatus::LimitReached {
        next_slot: None,
        queued: 4,
    };
    let limit = triage_line(&on, &report(limit), false).expect("a line");
    assert_eq!(
        limit.0.full(),
        "Hourly limit reached: 4 issues wait for a free run."
    );
    assert_eq!(limit.1, Some(TriageAct::Details));
    let failed = TriageStatus::Failed {
        reason: "claude exited with code 1".to_owned(),
    };
    let failed = triage_line(&on, &report(failed), false).expect("a line");
    assert_eq!(
        failed.0.full(),
        "Triage command failed: claude exited with code 1."
    );
    assert_eq!(failed.0.kind, LineKind::Down);
    let paused = status(SreRun::Paused { at: ago(0) }, &["a"]);
    assert_eq!(
        triage_line(&paused, &report(TriageStatus::NotSet), true),
        None
    );
}

#[test]
fn the_limit_details_never_invent_a_time() {
    let limit = TriageStatus::LimitReached {
        next_slot: None,
        queued: 1,
    };
    let (title, lines) = triage_details(&report(limit), UTC);
    assert_eq!(title, "Hourly limit reached");
    assert_eq!(
        lines,
        [
            "1 issue waits for a free run.",
            "When a run frees up is not known yet.",
            "Command: Claude Code."
        ]
    );
}

#[test]
fn amber_means_paused_or_triage_cannot_run_and_never_merely_off() {
    let on = status(SreRun::On, &["a"]);
    assert_eq!(warn(&on, &report(TriageStatus::On), UTC), None);
    assert_eq!(warn(&on, &report(TriageStatus::Off), UTC), None);
    assert_eq!(
        warn(&on, &report(TriageStatus::NotSet), UTC).as_deref(),
        Some("no triage command set")
    );
    let limit = TriageStatus::LimitReached {
        next_slot: None,
        queued: 2,
    };
    assert_eq!(
        warn(&on, &report(limit), UTC).as_deref(),
        Some("triage hourly limit reached")
    );
    let failed = TriageStatus::Failed {
        reason: "timed out".to_owned(),
    };
    assert_eq!(
        warn(&on, &report(failed), UTC).as_deref(),
        Some("triage command failed: timed out")
    );
    let paused = status(SreRun::Paused { at: ago(30) }, &["a"]);
    assert_eq!(
        warn(&paused, &report(TriageStatus::NotSet), UTC).as_deref(),
        Some("paused by you at 07:59:30; no triage command set")
    );
    let off = status(SreRun::Off, &[]);
    assert_eq!(warn(&off, &report(TriageStatus::NotSet), UTC), None);
}

#[test]
fn the_store_note_is_one_line() {
    assert_eq!(store_line(&[]), None);
    assert_eq!(
        store_line(&["sre-issues.json is not valid JSON".to_owned()]).as_deref(),
        Some("The agent's files could not be read or saved: sre-issues.json is not valid JSON")
    );
}

// derived: design/mock/index.html `SRE_NT` and the list's group heading ("Not triaged, 3 · No
// triage command set", "... · Triage automatically is off"): when no row of the Not triaged group
// holds a triage record, the heading says why triage is not running, from the status. A shared
// record reason (the engine's) stays as it is; Failed, LimitReached and On add nothing here (the
// failure's reason is on the compact line; limited issues carry their own record). Hand count:
// two issues with no record.
#[test]
fn the_not_triaged_heading_says_why_when_no_row_holds_a_record() {
    use crate::screens::sre::fixture::issue;
    use crate::screens::sre::model::{Group, GroupRows};
    use kubecortex_core::sre::Severity;
    let a = issue("staging-eu", "alpha", Severity::High, 60, 1);
    let b = issue("staging-eu", "bravo", Severity::Low, 30, 1);
    let group = GroupRows {
        group: Group::NotTriaged,
        rows: vec![&a, &b],
        note: None,
    };
    assert_eq!(
        group_heading(&group, &TriageStatus::NotSet),
        "Not triaged, 2 \u{b7} no triage command set"
    );
    assert_eq!(
        group_heading(&group, &TriageStatus::Off),
        "Not triaged, 2 \u{b7} triage automatically is off"
    );
    for quiet in [
        TriageStatus::On,
        TriageStatus::Failed {
            reason: "exit 1".to_owned(),
        },
        TriageStatus::LimitReached {
            next_slot: None,
            queued: 2,
        },
    ] {
        assert_eq!(group_heading(&group, &quiet), "Not triaged, 2");
    }
    let shared = GroupRows {
        note: Some("hourly limit reached".to_owned()),
        ..group
    };
    assert_eq!(
        group_heading(&shared, &TriageStatus::NotSet),
        "Not triaged, 2 \u{b7} hourly limit reached"
    );
}
