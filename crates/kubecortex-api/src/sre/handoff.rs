//! What an AI tool is handed for an issue (design section 5): the text of the handoff and the
//! JSON the MCP tools return. Built only from the issue (object identity, status, readings, the
//! What-changed list, marks), which holds nothing else: no Secret data, ConfigMap values, env
//! values, Helm values, manifests, tokens or log lines (design, "What a brief may contain
//! (D7)"). Cluster free text was masked where it entered a finding, and the final text is masked
//! again here, failing closed, so a reading built by other code cannot leak through this exit.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::book::IssueBook;
use kubecortex_core::sre::{Finding, Issue, IssueState, ReadingUnit, ReadingValue, WhatChanged};
use kubecortex_core::{ContextId, Freshness};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

/// The closing line of every handoff (design section 5).
pub const HANDOFF_CLOSING: &str = "Read the cluster through the kubecortex tools; propose changes \
for the user to confirm in the app. Do not change the cluster yourself.";

/// The word for a state, as the tools report it.
pub fn state_word(state: &IssueState) -> &'static str {
    match state {
        IssueState::Open => "open",
        IssueState::Cleared { .. } => "cleared",
        IssueState::Dismissed { .. } => "dismissed",
        IssueState::Snoozed { .. } => "snoozed",
        IssueState::Muted => "muted",
    }
}

fn millis(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn when(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at).map_or_else(|_| "an unknown time".to_owned(), |t| t.to_string())
}

fn freshness_word(freshness: Freshness) -> String {
    match freshness {
        Freshness::Live => "live".to_owned(),
        Freshness::Stale { since } => format!("stale since {}", when(since)),
        Freshness::Snapshot { at } => format!("snapshot at {}", when(at)),
    }
}

fn reading_text(value: &ReadingValue, unit: ReadingUnit) -> String {
    let suffix = match unit {
        ReadingUnit::Count | ReadingUnit::None => "",
        ReadingUnit::Seconds => " s",
        ReadingUnit::Bytes => " B",
        ReadingUnit::Days => " days",
    };
    match value {
        ReadingValue::Int(i) => format!("{i}{suffix}"),
        ReadingValue::Text(t) => t.clone(),
        ReadingValue::Time(t) => when(*t),
    }
}

/// The handoff text for `issue`.
pub fn handoff_text(issue: &Issue) -> String {
    let mut lines = vec![
        format!("KubeCortex issue: {}", issue.title),
        format!(
            "Severity {}; {}; context {}{}",
            issue.severity.label(),
            state_word(&issue.state),
            issue.context,
            issue
                .namespace
                .as_ref()
                .map_or(String::new(), |ns| format!(", namespace {ns}")),
        ),
        format!(
            "First seen {}; last seen {}. Triage: not triaged.",
            when(issue.first_seen),
            when(issue.last_seen)
        ),
        format!("The findings share a cause: {}.", issue.kind.why()),
        String::new(),
        "Evidence (read by the app's detectors):".to_owned(),
    ];
    for f in &issue.findings {
        lines.push(format!(
            "- {} on {} ({}, {})",
            f.detector.label(),
            super::group::object_text(&f.object),
            f.severity.label(),
            freshness_word(f.freshness)
        ));
        for r in &f.readings {
            lines.push(format!(
                "    {}: {}",
                r.what,
                reading_text(&r.value, r.unit)
            ));
        }
    }
    lines.push(String::new());
    lines.push("What changed before:".to_owned());
    match &issue.changes {
        WhatChanged::Recorded(list) => {
            for c in list {
                lines.push(format!(
                    "- {} {}{} at {}",
                    c.source.label(),
                    c.name,
                    c.revision
                        .as_ref()
                        .map_or(String::new(), |r| format!(" (revision {r})")),
                    when(c.at)
                ));
            }
        }
        WhatChanged::NothingInWindow => {
            lines.push("- nothing recorded in the window before the first finding".to_owned());
        }
        WhatChanged::NotRecorded { reason } => {
            lines.push(format!("- not recorded: {reason}"));
        }
    }
    lines.push(String::new());
    lines.push(HANDOFF_CLOSING.to_owned());
    let masked = crate::reads::mask_lines(&lines);
    let mut text = masked.lines.join("\n");
    if masked.withheld > 0 {
        let _written = write!(
            text,
            "\n({} line(s) withheld: they looked like credentials.)",
            masked.withheld
        );
    }
    text
}

fn finding_json(f: &Finding) -> Value {
    json!({
        "detector": f.detector.code(),
        "label": f.detector.label(),
        "severity": f.severity.label(),
        "object": {
            "kind": f.object.kind.as_str(),
            "namespace": f.object.namespace,
            "name": f.object.name,
        },
        "freshness": freshness_word(f.freshness),
        "first_seen_ms": millis(f.first_seen),
        "readings": f.readings.iter().map(|r| json!({
            "what": r.what,
            "value": reading_text(&r.value, r.unit),
        })).collect::<Vec<_>>(),
    })
}

fn sent_json(issue: &Issue) -> Value {
    match &issue.sent {
        None => Value::Null,
        Some(s) => json!({
            "at_ms": millis(s.at),
            "picked_up": s.picked_up.as_ref().map(|p| json!({
                "client": p.client,
                "at_ms": millis(p.at),
            })),
        }),
    }
}

/// One line of the issues list.
pub fn summary_json(issue: &Issue) -> Value {
    json!({
        "id": issue.id.as_str(),
        "title": issue.title,
        "severity": issue.severity.label(),
        "state": state_word(&issue.state),
        "context": issue.context.as_str(),
        "namespace": issue.namespace,
        "findings": issue.findings.len(),
        "sent": issue.sent.is_some(),
        "first_seen_ms": millis(issue.first_seen),
    })
}

/// The whole issue as the `kubecortex_issue` tool returns it.
pub fn issue_json(issue: &Issue) -> Value {
    let mut v = summary_json(issue);
    if let Some(map) = v.as_object_mut() {
        map.insert("shared_cause".to_owned(), json!(issue.kind.why()));
        map.insert("last_seen_ms".to_owned(), json!(millis(issue.last_seen)));
        map.insert("triage".to_owned(), json!("not triaged"));
        map.insert(
            "evidence".to_owned(),
            Value::Array(issue.findings.iter().map(finding_json).collect()),
        );
        map.insert(
            "what_changed_before".to_owned(),
            changes_json(&issue.changes),
        );
        map.insert("sent_mark".to_owned(), sent_json(issue));
        map.insert("handoff".to_owned(), json!(handoff_text(issue)));
    }
    v
}

fn changes_json(changes: &WhatChanged) -> Value {
    match changes {
        WhatChanged::Recorded(list) => json!({
            "result": "recorded",
            "changes": list.iter().map(|c| json!({
                "kind": c.source.label(),
                "name": c.name,
                "revision": c.revision,
                "at_ms": millis(c.at),
            })).collect::<Vec<_>>(),
        }),
        WhatChanged::NothingInWindow => json!({"result": "nothing_in_window"}),
        WhatChanged::NotRecorded { reason } => {
            json!({"result": "not_recorded", "reason": crate::reads::mask_text(reason)})
        }
    }
}

/// The issues an AI tool may see, in the order `kubecortex_issues` lists them: the outbox first
/// (sent issues, newest sent first; a sent issue that has cleared stays, labelled), then open
/// issues that were not sent (worst severity first, then oldest). Issues on contexts that are
/// not exposed are left out entirely (design section 5: no more access than the one context).
pub fn visible_issues<'a>(
    book: &'a IssueBook,
    exposed: &dyn Fn(&ContextId) -> bool,
) -> Vec<&'a Issue> {
    let mut sent: Vec<&Issue> = book
        .issues()
        .into_iter()
        .filter(|i| exposed(&i.context))
        .filter(|i| i.sent.is_some() && !matches!(i.state, IssueState::Dismissed { .. }))
        .collect();
    sent.sort_by(|a, b| {
        let at = |i: &Issue| i.sent.as_ref().map(|s| s.at);
        at(b).cmp(&at(a)).then_with(|| a.id.cmp(&b.id))
    });
    let mut open: Vec<&Issue> = book
        .issues()
        .into_iter()
        .filter(|i| exposed(&i.context))
        .filter(|i| i.sent.is_none() && i.state == IssueState::Open)
        .collect();
    open.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.first_seen.cmp(&b.first_seen))
            .then_with(|| a.id.cmp(&b.id))
    });
    sent.extend(open);
    sent
}
