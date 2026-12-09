//! Fictional issues for the SRE agent tests (rule E7): made-up contexts, namespaces and names.
//! Times are counted back from `kubecortex_api::fixture_epoch`, the test clock's zero.

use kubecortex_api::fixture_epoch;
use kubecortex_core::sre::{
    DetectorKind, Finding, FindingKey, FindingState, GroupKind, Issue, IssueId, IssueState,
    Severity, Triage, TriageBasis, TriageResult, TriageVerdict, WhatChanged,
};
use kubecortex_core::{ContextId, Freshness, ObjectRef, ResourceKind};
use std::time::{Duration, SystemTime};

/// `secs` before the test clock's zero.
pub(crate) fn ago(secs: u64) -> SystemTime {
    fixture_epoch() - Duration::from_secs(secs)
}

/// An open issue on `context`, first seen `age` seconds before the clock's zero, with
/// `findings` findings (pods `<subject>-0`, `<subject>-1`, ...), never looked at, not triaged.
pub(crate) fn issue(
    context: &str,
    subject: &str,
    severity: Severity,
    age: u64,
    findings: usize,
) -> Issue {
    let ctx = ContextId(context.to_owned());
    let found: Vec<Finding> = (0..findings)
        .map(|n| {
            let object = ObjectRef {
                context: ctx.clone(),
                namespace: Some("shop".to_owned()),
                kind: ResourceKind::Pod,
                name: format!("{subject}-{n}"),
            };
            Finding {
                key: FindingKey::new(&ctx, DetectorKind::CrashLoop, &object),
                detector: DetectorKind::CrashLoop,
                object,
                context: ctx.clone(),
                namespace: Some("shop".to_owned()),
                severity,
                first_seen: ago(age),
                last_seen: ago(0),
                checked_at: ago(0),
                freshness: Freshness::Live,
                readings: Vec::new(),
                state: FindingState::Open,
            }
        })
        .collect();
    Issue {
        id: IssueId::new(&ctx, GroupKind::Owner, subject),
        context: ctx,
        kind: GroupKind::Owner,
        subject: format!("Deployment {subject}"),
        title: format!("{subject} keeps restarting"),
        severity,
        findings: found,
        namespace: Some("shop".to_owned()),
        first_seen: ago(age),
        last_seen: ago(0),
        state: IssueState::Open,
        absent_since: None,
        reopened: 0,
        seen_at: None,
        muted_findings: 0,
        sent: None,
        changes: WhatChanged::NothingInWindow,
        triage: None,
        explain: Vec::new(),
    }
}

/// `issue` judged `verdict` by "Claude Code".
pub(crate) fn judged(mut issue: Issue, verdict: TriageVerdict) -> Issue {
    issue.triage = Some(record(
        &issue,
        TriageResult::Verdict {
            verdict,
            reason: "fictional reason".to_owned(),
        },
    ));
    issue
}

/// `issue` with a triage record that says why it has no verdict.
pub(crate) fn not_triaged(mut issue: Issue, reason: &str) -> Issue {
    issue.triage = Some(record(
        &issue,
        TriageResult::NotTriaged {
            reason: reason.to_owned(),
        },
    ));
    issue
}

fn record(issue: &Issue, result: TriageResult) -> Triage {
    Triage {
        result,
        by: "Claude Code".to_owned(),
        at: issue.last_seen,
        basis: TriageBasis {
            severity: issue.severity,
            detectors: vec![DetectorKind::CrashLoop],
            findings: u32::try_from(issue.findings.len()).unwrap_or(u32::MAX),
        },
    }
}
