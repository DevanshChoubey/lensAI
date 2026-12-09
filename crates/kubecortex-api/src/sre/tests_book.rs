//! The issue lifecycle. Expected values are `derived` by hand from `docs/plans/wave-32.md`
//! ("Decisions that are mine": quiet period 5 min, snooze 1 h / 1 day, dismissed stays dismissed
//! while findings continue and is consumed by a clear, a sent issue still clears) and the design
//! section 2 ("An issue clears when all its findings clear for a quiet period, and reopens if they
//! return"). Times are hand-written offsets from a fixed `t0`.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::book::{BookError, IssueBook, Run};
use super::group::Links;
use super::thresholds::Thresholds;
use kubecortex_core::sre::{
    DetectorKind as D, Finding, FindingState, GroupKind, IssueId, IssueState, MuteScope, SnoozeFor,
    WhatChanged,
};
use kubecortex_core::{ContextId, Freshness, ObjectRef, ResourceKind as K};
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn at(secs: u64) -> SystemTime {
    t0() + Duration::from_secs(secs)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn pod(context: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(context),
        namespace: Some("payments".to_owned()),
        kind: K::Pod,
        name: name.to_owned(),
    }
}

fn finding(context: &str, detector: D, object: ObjectRef, first: u64) -> Finding {
    Finding {
        key: kubecortex_core::sre::FindingKey::new(&ctx(context), detector, &object),
        detector,
        namespace: object.namespace.clone(),
        object,
        context: ctx(context),
        severity: detector.severity(),
        first_seen: at(first),
        last_seen: at(first),
        checked_at: at(first),
        freshness: Freshness::Live,
        readings: vec![],
        state: FindingState::Open,
    }
}

fn run(context: &str, now: u64, findings: Vec<Finding>) -> Run {
    Run {
        context: ctx(context),
        now: at(now),
        findings,
        links: Links::default(),
        not_run: BTreeSet::new(),
        changes: WhatChanged::NotRecorded {
            reason: "not read".to_owned(),
        },
    }
}

fn th() -> Thresholds {
    Thresholds::default()
}

fn id(context: &str, name: &str) -> IssueId {
    IssueId::new(
        &ctx(context),
        GroupKind::Owner,
        &format!("Pod payments/{name}"),
    )
}

#[test]
fn a_new_group_opens_an_issue_that_is_new() {
    let mut book = IssueBook::default();
    let f = finding("c", D::CrashLoop, pod("c", "a"), 0);
    let report = book.apply_run(&run("c", 10, vec![f]), &th());
    assert_eq!(report.opened, vec![id("c", "a")]);
    let issue = book.get(&id("c", "a")).unwrap();
    assert_eq!(issue.state, IssueState::Open);
    assert!(issue.is_new());
    assert_eq!(issue.first_seen, at(0));
    assert_eq!(issue.title, "Crash loop on Pod payments/a");
}

/// derived (quiet period 5 min = 300 s): absent from t=100; at 399 s (299 s absent) still open;
/// at 400 s (300 s absent) cleared since 400.
#[test]
fn an_issue_clears_after_the_quiet_period_and_not_before() {
    let mut book = IssueBook::default();
    book.apply_run(
        &run("c", 0, vec![finding("c", D::CrashLoop, pod("c", "a"), 0)]),
        &th(),
    );
    book.apply_run(&run("c", 100, vec![]), &th());
    assert_eq!(book.get(&id("c", "a")).unwrap().absent_since, Some(at(100)));
    book.apply_run(&run("c", 399, vec![]), &th());
    assert_eq!(book.get(&id("c", "a")).unwrap().state, IssueState::Open);
    let report = book.apply_run(&run("c", 400, vec![]), &th());
    assert_eq!(report.cleared, vec![id("c", "a")]);
    assert_eq!(
        book.get(&id("c", "a")).unwrap().state,
        IssueState::Cleared { since: at(400) }
    );
}

/// derived: a blip shorter than the quiet period does not clear and resets the absence.
#[test]
fn findings_returning_inside_the_quiet_period_reset_the_absence() {
    let mut book = IssueBook::default();
    let f = || finding("c", D::CrashLoop, pod("c", "a"), 0);
    book.apply_run(&run("c", 0, vec![f()]), &th());
    book.apply_run(&run("c", 100, vec![]), &th());
    book.apply_run(&run("c", 200, vec![f()]), &th());
    let issue = book.get(&id("c", "a")).unwrap();
    assert_eq!(issue.state, IssueState::Open);
    assert_eq!(issue.absent_since, None);
    assert_eq!(issue.reopened, 0);
}

/// derived: after clearing, a return reopens (count 1) and its findings count as new (their
/// first_seen is the return's, not the old one).
#[test]
fn a_cleared_issue_reopens_when_findings_return() {
    let mut book = IssueBook::default();
    book.apply_run(
        &run("c", 0, vec![finding("c", D::CrashLoop, pod("c", "a"), 0)]),
        &th(),
    );
    book.apply_run(&run("c", 10, vec![]), &th());
    book.apply_run(&run("c", 400, vec![]), &th());
    book.mark_seen(&id("c", "a"), at(500)).unwrap();
    let report = book.apply_run(
        &run(
            "c",
            900,
            vec![finding("c", D::CrashLoop, pod("c", "a"), 900)],
        ),
        &th(),
    );
    assert_eq!(report.reopened, vec![id("c", "a")]);
    let issue = book.get(&id("c", "a")).unwrap();
    assert_eq!(issue.state, IssueState::Open);
    assert_eq!(issue.reopened, 1);
    assert!(issue.is_new());
}

/// derived (A1): a run in which the detector could not run says nothing about its findings, so the
/// issue does not clear however long it is absent.
#[test]
fn an_unsupported_detector_never_clears_its_issues() {
    let mut book = IssueBook::default();
    book.apply_run(
        &run("c", 0, vec![finding("c", D::CrashLoop, pod("c", "a"), 0)]),
        &th(),
    );
    let mut r = run("c", 10_000, vec![]);
    r.not_run.insert(D::CrashLoop);
    let report = book.apply_run(&r, &th());
    assert_eq!(report.cleared.len(), 0);
    assert_eq!(book.get(&id("c", "a")).unwrap().state, IssueState::Open);
}

/// derived: a run on one context leaves another context's issues alone.
#[test]
fn a_run_touches_only_its_own_context() {
    let mut book = IssueBook::default();
    book.apply_run(
        &run(
            "c1",
            0,
            vec![finding("c1", D::CrashLoop, pod("c1", "a"), 0)],
        ),
        &th(),
    );
    book.apply_run(&run("c2", 10_000, vec![]), &th());
    assert_eq!(book.get(&id("c1", "a")).unwrap().state, IssueState::Open);
    assert_eq!(book.get(&id("c1", "a")).unwrap().absent_since, None);
}

/// derived: a `Waiting` finding does not make an issue; once it opens, it does.
#[test]
fn waiting_findings_make_no_issue() {
    let mut book = IssueBook::default();
    let mut f = finding("c", D::PendingPod, pod("c", "a"), 0);
    f.state = FindingState::Waiting {
        opens_incident_at: at(900),
    };
    book.apply_run(&run("c", 10, vec![f]), &th());
    assert_eq!(book.issues().len(), 0);
}

/// derived (plan): dismissed stays dismissed while findings continue; after the quiet period
/// the dismissal is consumed (Cleared); a later return opens a fresh Open issue.
#[test]
fn dismissed_stays_while_findings_continue_and_is_consumed_by_a_clear() {
    let mut book = IssueBook::default();
    let f = |first| finding("c", D::CrashLoop, pod("c", "a"), first);
    book.apply_run(&run("c", 0, vec![f(0)]), &th());
    book.dismiss(&id("c", "a"), Some("known".to_owned()), at(5))
        .unwrap();
    book.apply_run(&run("c", 100, vec![f(0)]), &th());
    assert!(matches!(
        book.get(&id("c", "a")).unwrap().state,
        IssueState::Dismissed { .. }
    ));
    book.apply_run(&run("c", 200, vec![]), &th());
    book.apply_run(&run("c", 500, vec![]), &th());
    assert!(matches!(
        book.get(&id("c", "a")).unwrap().state,
        IssueState::Cleared { .. }
    ));
    book.apply_run(&run("c", 600, vec![f(600)]), &th());
    assert_eq!(book.get(&id("c", "a")).unwrap().state, IssueState::Open);
}

/// derived: snooze for 1 h = 3600 s: at 3599 s after it still snoozed, at 3600 s open again.
#[test]
fn a_snooze_ends_at_its_time() {
    let mut book = IssueBook::default();
    let f = || finding("c", D::CrashLoop, pod("c", "a"), 0);
    book.apply_run(&run("c", 0, vec![f()]), &th());
    book.snooze(&id("c", "a"), SnoozeFor::Hour, at(0)).unwrap();
    assert_eq!(
        book.get(&id("c", "a")).unwrap().state,
        IssueState::Snoozed { until: at(3600) }
    );
    book.apply_run(&run("c", 3599, vec![f()]), &th());
    assert!(matches!(
        book.get(&id("c", "a")).unwrap().state,
        IssueState::Snoozed { .. }
    ));
    book.apply_run(&run("c", 3600, vec![f()]), &th());
    assert_eq!(book.get(&id("c", "a")).unwrap().state, IssueState::Open);
    assert_eq!(SnoozeFor::Day.duration(), Duration::from_hours(24));
}

/// derived: a mute rule (detector + namespace) drops the matching findings before grouping; an
/// issue left with none only because of the mute is `Muted`, with the count kept; other detectors
/// in the namespace are untouched.
#[test]
fn a_mute_rule_hides_a_kind_in_a_scope() {
    let mut book = IssueBook::default();
    let a = || finding("c", D::CrashLoop, pod("c", "a"), 0);
    let b = || finding("c", D::ImagePull, pod("c", "b"), 0);
    book.apply_run(&run("c", 0, vec![a(), b()]), &th());
    book.mute(
        ctx("c"),
        D::CrashLoop,
        MuteScope::Namespace("payments".to_owned()),
    );
    let report = book.apply_run(&run("c", 10, vec![a(), b()]), &th());
    assert_eq!(report.muted, vec![id("c", "a")]);
    let issue = book.get(&id("c", "a")).unwrap();
    assert_eq!(issue.state, IssueState::Muted);
    assert_eq!(issue.muted_findings, 1);
    assert_eq!(book.get(&id("c", "b")).unwrap().state, IssueState::Open);
    assert_eq!(book.mutes().len(), 1);
}

/// derived: sending marks the issue; the first pickup is kept, a second client does not replace
/// it; a sent issue still clears; sending a non-open issue is refused with a typed error.
#[test]
fn send_and_pickup_are_marks_and_a_sent_issue_still_clears() {
    let mut book = IssueBook::default();
    book.apply_run(
        &run("c", 0, vec![finding("c", D::CrashLoop, pod("c", "a"), 0)]),
        &th(),
    );
    book.send(&id("c", "a"), at(20)).unwrap();
    book.picked_up(&id("c", "a"), "claude-code", at(30))
        .unwrap();
    book.picked_up(&id("c", "a"), "cursor", at(40)).unwrap();
    let sent = book.get(&id("c", "a")).unwrap().sent.clone().unwrap();
    assert_eq!(sent.at, at(20));
    let p = sent.picked_up.unwrap();
    assert_eq!((p.client.as_str(), p.at), ("claude-code", at(30)));
    book.apply_run(&run("c", 100, vec![]), &th());
    book.apply_run(&run("c", 400, vec![]), &th());
    let issue = book.get(&id("c", "a")).unwrap();
    assert!(matches!(issue.state, IssueState::Cleared { .. }));
    assert!(issue.sent.is_some());
    assert!(matches!(
        book.send(&id("c", "a"), at(500)),
        Err(BookError::NotOpen { .. })
    ));
    assert!(matches!(
        book.send(&IssueId("x".to_owned()), at(500)),
        Err(BookError::NotFound { .. })
    ));
    // a pickup of an unsent issue is not recorded
    book.apply_run(
        &run(
            "c",
            600,
            vec![finding("c", D::ImagePull, pod("c", "z"), 600)],
        ),
        &th(),
    );
    assert!(matches!(
        book.picked_up(&id("c", "z"), "cursor", at(610)),
        Err(BookError::NotSent { .. })
    ));
}

/// derived: new until looked at; a finding first seen after the look makes it new again, and
/// counts as one new finding.
#[test]
fn new_since_you_last_looked() {
    let mut book = IssueBook::default();
    let a = pod("c", "a");
    // two findings, one issue (same object)
    let f1 = finding("c", D::CrashLoop, a.clone(), 0);
    book.apply_run(&run("c", 10, vec![f1.clone()]), &th());
    assert!(book.get(&id("c", "a")).unwrap().is_new());
    book.mark_seen(&id("c", "a"), at(20)).unwrap();
    assert!(!book.get(&id("c", "a")).unwrap().is_new());
    let f2 = finding("c", D::OomKill, a, 30);
    book.apply_run(&run("c", 40, vec![f1, f2]), &th());
    let issue = book.get(&id("c", "a")).unwrap();
    assert!(issue.is_new());
    assert_eq!(issue.new_findings(), 1);
}

/// derived (Wave 33): an issue keeps at most 20 "Explain more" answers, oldest dropped first;
/// a missing id is `NotFound`; the rail badge counts open issues judged `NeedsAttention` only.
#[test]
fn explain_answers_are_capped_and_the_badge_counts_open_needs_attention() {
    use super::book::MAX_EXPLAIN_ANSWERS;
    use kubecortex_core::sre::{ExplainAnswer, Triage, TriageResult, TriageVerdict};
    let mut book = IssueBook::from_parts(vec![crate::sre::triage::tests_brief::issue()], vec![]);
    let id = book.issues()[0].id.clone();
    let now = std::time::UNIX_EPOCH;
    for n in 0..(MAX_EXPLAIN_ANSWERS + 3) {
        book.add_explain(
            &id,
            ExplainAnswer {
                question: format!("q{n}"),
                text: String::new(),
                by: "x".to_owned(),
                at: now,
            },
        )
        .unwrap();
    }
    let kept = &book.get(&id).unwrap().explain;
    assert_eq!(kept.len(), MAX_EXPLAIN_ANSWERS);
    assert_eq!(kept[0].question, "q3");
    assert!(matches!(
        book.add_explain(&IssueId("nope".to_owned()), kept[0].clone()),
        Err(BookError::NotFound { .. })
    ));
    let basis = book.get(&id).unwrap().basis();
    let triage = |verdict| Triage {
        result: TriageResult::Verdict {
            verdict,
            reason: "r".to_owned(),
        },
        by: "x".to_owned(),
        at: now,
        basis: basis.clone(),
    };
    book.set_triage(&id, triage(TriageVerdict::CanWait))
        .unwrap();
    assert_eq!(book.needs_attention_count(), 0);
    book.set_triage(&id, triage(TriageVerdict::NeedsAttention))
        .unwrap();
    assert_eq!(book.needs_attention_count(), 1);
    book.dismiss(&id, None, now).unwrap();
    assert_eq!(
        book.needs_attention_count(),
        0,
        "dismissed issues are not counted"
    );
}

/// derived (docs/plans/wave-35.md, Design): a push is recorded only for an issue in the outbox; a
/// new attempt replaces the last outcome; among a session's results a written line is kept over a
/// later failure and a failure over a queued hand-over.
#[test]
fn push_outcomes_follow_the_outbox_and_keep_the_one_that_says_most() {
    use kubecortex_core::sre::ChannelPush as P;
    let mut book = IssueBook::default();
    book.apply_run(
        &run(
            "staging-eu",
            0,
            vec![finding(
                "staging-eu",
                D::CrashLoop,
                pod("staging-eu", "a"),
                0,
            )],
        ),
        &th(),
    );
    let issue = id("staging-eu", "a");
    assert!(matches!(
        book.begin_push(&issue, P::Queued),
        Err(BookError::NotSent { .. })
    ));
    book.send(&issue, at(1)).unwrap();
    assert_eq!(book.get(&issue).unwrap().sent.as_ref().unwrap().push, None);
    book.begin_push(&issue, P::Queued).unwrap();
    let failed = P::Failed {
        reason: "closed".to_owned(),
    };
    book.record_push(&issue, failed.clone()).unwrap();
    assert_eq!(
        book.get(&issue).unwrap().sent.as_ref().unwrap().push,
        Some(failed)
    );
    let written = P::Written {
        client: "editor".to_owned(),
        at: at(2),
    };
    book.record_push(&issue, written.clone()).unwrap();
    book.record_push(
        &issue,
        P::Failed {
            reason: "again".to_owned(),
        },
    )
    .unwrap();
    assert_eq!(
        book.get(&issue).unwrap().sent.as_ref().unwrap().push,
        Some(written)
    );
    // A new attempt starts over.
    book.begin_push(&issue, P::NoSession).unwrap();
    assert_eq!(
        book.get(&issue).unwrap().sent.as_ref().unwrap().push,
        Some(P::NoSession)
    );
    assert!(matches!(
        book.record_push(&id("staging-eu", "zz"), P::Queued),
        Err(BookError::NotFound { .. })
    ));
}
