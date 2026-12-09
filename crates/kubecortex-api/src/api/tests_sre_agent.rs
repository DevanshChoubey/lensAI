//! The SRE agent's state and the actions on issues through `Api` (Wave 34). Expected values are
//! `derived` from the mock's NOTES.md "SRE agent (2026-12-09)" (off, paused, on; the badge counts
//! the issues that need attention; Dismiss, Snooze, Mute and Send to AI), the design doc
//! sections 4 and 5, rule A1 (no claim without a recorded pass behind it) and a hand count of the
//! scripted issues below.
#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support::api_over_fixture;
use crate::FixtureBackend;
use crate::sre::book::IssueBook;
use crate::sre::detect::{Coverage, Detection, Outcome};
use crate::sre::triage::tests_brief::issue;
use crate::sre::{Links, Run};
use kubecortex_core::ContextId;
use kubecortex_core::sre::{
    DetectorKind, GroupKind, Issue, IssueId, IssueState, MuteScope, SnoozeFor, Triage, TriageBasis,
    TriageResult, TriageVerdict, WhatChanged,
};
use std::collections::BTreeSet;

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn api() -> Api {
    api_over_fixture(FixtureBackend::demo()).0
}

fn judged(mut i: Issue, name: &str, verdict: Option<TriageVerdict>) -> Issue {
    i.id = IssueId::new(&i.context, GroupKind::Owner, name);
    i.subject = name.to_owned();
    i.triage = verdict.map(|verdict| Triage {
        result: TriageResult::Verdict {
            verdict,
            reason: "scripted".to_owned(),
        },
        by: "Claude Code".to_owned(),
        at: i.last_seen,
        basis: TriageBasis {
            severity: i.severity,
            detectors: vec![],
            findings: 0,
        },
    });
    i
}

/// Three open issues judged NeedsAttention, one CanWait, one not triaged, one NeedsAttention that
/// is dismissed: a hand count says 3 need attention.
fn scripted(api: &Api) {
    let mut dismissed = judged(issue(), "dismissed", Some(TriageVerdict::NeedsAttention));
    dismissed.state = IssueState::Dismissed {
        at: dismissed.last_seen,
        reason: None,
    };
    let all = vec![
        judged(issue(), "a", Some(TriageVerdict::NeedsAttention)),
        judged(issue(), "b", Some(TriageVerdict::NeedsAttention)),
        judged(issue(), "c", Some(TriageVerdict::NeedsAttention)),
        judged(issue(), "d", Some(TriageVerdict::CanWait)),
        judged(issue(), "e", None),
        dismissed,
    ];
    api.with_sre_issues(|b| *b = IssueBook::from_parts(all, vec![]));
}

#[test]
fn the_agent_is_off_until_the_user_turns_it_on_and_pausing_needs_it_on() {
    let api = api();
    assert_eq!(api.sre_status().run, super::SreRun::Off);
    api.sre_pause();
    assert_eq!(
        api.sre_status().run,
        super::SreRun::Off,
        "a pause needs the agent on"
    );
    api.sre_set_on(true);
    assert_eq!(api.sre_status().run, super::SreRun::On);
    api.sre_pause();
    let at = api.now();
    assert_eq!(api.sre_status().run, super::SreRun::Paused { at });
    api.sre_resume();
    assert_eq!(api.sre_status().run, super::SreRun::On);
    api.sre_pause();
    api.sre_set_on(false);
    api.sre_set_on(true);
    assert_eq!(
        api.sre_status().run,
        super::SreRun::On,
        "off clears the pause"
    );
}

#[test]
fn watched_contexts_are_sorted_and_start_empty() {
    let api = api();
    assert_eq!(api.sre_status().watched, Vec::<ContextId>::new());
    api.sre_set_watched(&ctx("staging-eu"), true);
    api.sre_set_watched(&ctx("kind-dev"), true);
    api.sre_set_watched(&ctx("kind-dev"), true);
    assert_eq!(
        api.sre_status().watched,
        vec![ctx("kind-dev"), ctx("staging-eu")]
    );
    api.sre_set_watched(&ctx("kind-dev"), false);
    assert_eq!(api.sre_status().watched, vec![ctx("staging-eu")]);
}

/// derived (mock NOTES, "count of issues that need attention"; owner rule PR 56): the badge equals
/// the rows of the Needs attention group: open, judged NeedsAttention. Scripted: 3 (the
/// dismissed one does not count). Off shows nothing.
#[test]
fn the_badge_counts_the_rows_of_the_needs_attention_group() {
    let api = api();
    scripted(&api);
    assert_eq!(api.sre_needs_attention(), 0, "off: no badge");
    api.sre_set_on(true);
    let rows = api
        .sre_issues()
        .iter()
        .filter(|i| super::needs_attention(i))
        .count();
    assert_eq!(rows, 3);
    assert_eq!(api.sre_needs_attention(), rows);
}

fn line(detector: DetectorKind, outcome: Outcome) -> Coverage {
    Coverage { detector, outcome }
}

/// derived (rule A1, mock "Why not N"): no pass, no coverage; a pass with 21 detectors run and 3
/// unsupported says 22 of 25 with each reason; a watched context with no pass waits.
#[test]
fn coverage_exists_only_for_a_recorded_pass_and_names_each_gap() {
    let api = api();
    api.sre_set_on(true);
    api.sre_set_watched(&ctx("staging-eu"), true);
    api.sre_set_watched(&ctx("kind-dev"), true);
    assert_eq!(api.sre_status().coverage, None);
    assert_eq!(api.sre_status().last_pass, None);
    let unsupported = [
        DetectorKind::PvcNearFull,
        DetectorKind::EventSpike,
        DetectorKind::OperatorConditionFalse,
    ];
    let coverage = DetectorKind::ALL
        .iter()
        .map(|d| {
            if unsupported.contains(d) {
                line(
                    *d,
                    Outcome::Unsupported {
                        reason: format!("no input for {}", d.label()),
                    },
                )
            } else {
                line(*d, Outcome::Ran { unchecked: vec![] })
            }
        })
        .collect();
    let run = Run {
        context: ctx("staging-eu"),
        now: api.now(),
        findings: vec![],
        links: Links::default(),
        not_run: BTreeSet::new(),
        changes: WhatChanged::NothingInWindow,
    };
    api.sre_record_pass(
        &run,
        &Detection {
            findings: vec![],
            coverage,
        },
    );
    let status = api.sre_status();
    assert_eq!(status.last_pass, Some(api.now()));
    let cov = status.coverage.unwrap();
    assert_eq!(
        (cov.ran, cov.of),
        (22, 25),
        "25 detectors since Wave 37, 3 scripted unsupported"
    );
    assert_eq!(cov.gaps.len(), 3);
    assert!(
        cov.gaps
            .iter()
            .all(|g| g.context == ctx("staging-eu") && !g.partial)
    );
    assert_eq!(cov.waiting, vec![ctx("kind-dev")]);
}

/// derived (design section 4 "Dismiss (with optional reason)", "Snooze (1 h, 1 day)", "Mute this
/// kind here (a rule: detector + namespace/owner)"): each changes the issue as named and is
/// kept across a restart; the issue's own worst finding names the rule.
#[test]
fn dismiss_snooze_and_mute_change_the_issue_and_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let api = api().with_sre_dir(dir.path());
    scripted(&api);
    api.sre_set_on(true);
    api.sre_set_watched(&ctx("staging-eu"), true);
    api.sre_pause();
    let id = |n: &str| IssueId::new(&ctx("staging-eu"), GroupKind::Owner, n);
    api.sre_dismiss(&id("a"), Some("single replica on purpose".to_owned()))
        .unwrap();
    api.sre_snooze(&id("b"), SnoozeFor::Hour).unwrap();
    let rule = api.sre_mute_rule(&id("c")).unwrap();
    assert_eq!(rule.detector, DetectorKind::CrashLoop);
    assert_eq!(rule.context, ctx("staging-eu"));
    assert_eq!(rule.scope, MuteScope::Owner("c".to_owned()));
    api.sre_mute(rule.clone());
    assert!(
        api.sre_dismiss(&id("a"), None).is_err(),
        "already dismissed"
    );
    assert!(api.sre_dismiss(&id("nope"), None).is_err());

    let again = self::api().with_sre_dir(dir.path());
    let a = again.sre_issue(&id("a")).unwrap();
    assert!(
        matches!(a.state, IssueState::Dismissed { reason: Some(ref r), .. } if r == "single replica on purpose")
    );
    assert!(matches!(
        again.sre_issue(&id("b")).unwrap().state,
        IssueState::Snoozed { .. }
    ));
    assert_eq!(again.sre_mutes(), vec![rule.clone()]);
    let s = again.sre_status();
    assert!(
        matches!(s.run, super::SreRun::Paused { .. }),
        "a pause survives a restart"
    );
    assert_eq!(s.watched, vec![ctx("staging-eu")]);
    assert!(again.sre_unmute(&rule));
    assert!(!again.sre_unmute(&rule));
}

/// derived (design section 5): Send to AI puts the issue in the outbox; with no MCP session the
/// push outcome is recorded on it and is not a delivery claim. A second send of a sent issue is
/// still allowed ("Send again").
#[test]
fn send_marks_the_outbox_and_records_what_the_push_could_say() {
    let api = api();
    scripted(&api);
    let a = IssueId::new(&ctx("staging-eu"), GroupKind::Owner, "a");
    let push = api.sre_send(&a).unwrap();
    let sent = api.sre_issue(&a).unwrap().sent.unwrap();
    assert_eq!(sent.at, api.now());
    assert_eq!(sent.push, Some(push));
    assert!(api.sre_send(&a).is_ok());
    let dismissed = IssueId::new(&ctx("staging-eu"), GroupKind::Owner, "dismissed");
    assert!(
        api.sre_send(&dismissed).is_err(),
        "only an open issue is sent"
    );
}

/// derived (owner decision 2026-12-09, recorded in the design doc): the preset words, per preset.
#[test]
fn each_preset_says_what_its_command_can_see() {
    use kubecortex_core::TriagePreset as P;
    assert!(P::ClaudeCode.sees().contains("every tool off"));
    assert!(P::Codex.sees().contains("home folder"));
    assert!(P::Codex.sees().contains("~/.kube/config"));
    assert!(P::Custom.sees().starts_with("Whatever that command does"));
    assert!(P::Ollama.sees().contains("no tools"));
    assert!(P::Gemini.sees().contains("home folder"));
}

/// derived: docs/plans/wave-34.md (the Problems row's "Open issue", design/mock/NOTES.md nav
/// table: "'Open issue' on a Problems or pod notice") and rule F7 (no dead button): an object
/// leads to an issue only when that issue is Open and one of its findings is about the object.
/// Several open issues citing it: the first by id order (rule A7). Hand-built book: `k`
/// (dismissed) and `m`, `z` (open) cite `payments/api-1`; `m` also cites `payments/api-2`; `n`
/// (snoozed) cites `payments/api-3`. Ids share the prefix `staging-eu|<owner code>|`, so they sort
/// by subject: `k` < `m` < `n` < `z`. So api-1 and api-2 lead to `m`; api-3 (snoozed only), an
/// uncited pod and api-1 on another context lead nowhere. While the agent is off its screen shows
/// no issue (the Off state, like the badge's 0), so nothing leads anywhere.
#[test]
fn an_object_leads_to_the_first_open_issue_that_cites_it() {
    use kubecortex_core::{ObjectRef, ResourceKind};
    let pod = |context: &str, name: &str| ObjectRef {
        context: ctx(context),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: name.to_owned(),
    };
    let citing = |name: &str, objects: &[ObjectRef], state: IssueState| {
        let mut i = judged(issue(), name, None);
        let template = i.findings[0].clone();
        i.findings = objects
            .iter()
            .map(|o| {
                let mut f = template.clone();
                f.object = o.clone();
                f
            })
            .collect();
        i.state = state;
        i
    };
    let base = issue();
    let dismissed = IssueState::Dismissed {
        at: base.last_seen,
        reason: None,
    };
    let snoozed = IssueState::Snoozed {
        until: base.last_seen,
    };
    let api = api();
    api.with_sre_issues(|b| {
        *b = IssueBook::from_parts(
            vec![
                citing("z", &[pod("staging-eu", "api-1")], IssueState::Open),
                citing("k", &[pod("staging-eu", "api-1")], dismissed),
                citing(
                    "m",
                    &[pod("staging-eu", "api-1"), pod("staging-eu", "api-2")],
                    IssueState::Open,
                ),
                citing("n", &[pod("staging-eu", "api-3")], snoozed),
            ],
            vec![],
        );
    });
    let id = |n: &str| IssueId::new(&ctx("staging-eu"), GroupKind::Owner, n);
    assert_eq!(api.sre_issue_for(&pod("staging-eu", "api-1")), None, "off");
    api.sre_set_on(true);
    assert_eq!(
        api.sre_issue_for(&pod("staging-eu", "api-1")),
        Some(id("m"))
    );
    assert_eq!(
        api.sre_issue_for(&pod("staging-eu", "api-2")),
        Some(id("m"))
    );
    assert_eq!(api.sre_issue_for(&pod("staging-eu", "api-3")), None);
    assert_eq!(api.sre_issue_for(&pod("staging-eu", "web-9")), None);
    assert_eq!(api.sre_issue_for(&pod("kind-dev", "api-1")), None);
    api.sre_pause();
    assert_eq!(
        api.sre_issue_for(&pod("staging-eu", "api-1")),
        Some(id("m")),
        "paused: the screen still shows what the agent saw"
    );
}
