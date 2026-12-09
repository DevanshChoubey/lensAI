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
use kubecortex_core::sre::{
    Finding, Issue, IssueState, ReadingUnit, ReadingValue, TriageResult, WhatChanged,
};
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

/// The first lines of an issue's facts: identity, severity, state, times and the shared cause.
/// Shared by the handoff and the triage brief, so there is one list of what an AI may be told.
pub(super) fn header_lines(issue: &Issue) -> Vec<String> {
    vec![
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
            "First seen {}; last seen {}.",
            when(issue.first_seen),
            when(issue.last_seen)
        ),
        format!("The findings share a cause: {}.", issue.kind.why()),
    ]
}

/// The evidence and What-changed-before lines, from the issue's findings and change list only.
pub(super) fn body_lines(issue: &Issue) -> Vec<String> {
    let mut lines = vec![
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
    lines
}

/// Whether a line must not leave the app even after masking: it names a kubeconfig or a
/// service-account token path, or holds an environment assignment (`NAME=value`). Masking
/// (`reads::mask`) knows credentials by key name only, so this is the second, fail-closed check
/// (design, "What a brief may contain": never env var values, never kubeconfig paths).
fn must_withhold(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if lower.contains("kubeconfig")
        || lower.contains(".kube/")
        || lower.contains(".kube\\")
        || lower.contains("/var/run/secrets/")
    {
        return true;
    }
    line.split_whitespace().any(|word| {
        word.split_once('=').is_some_and(|(name, _)| {
            name.len() >= 3
                && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        })
    })
}

/// Masks `lines` and withholds the ones [`must_withhold`] names; the text, with a closing note
/// when anything was withheld, and how many lines were.
pub(super) fn finish(lines: &[String]) -> (String, usize) {
    // One entry may hold several lines (a reading with a newline in it): mask them as lines, so
    // a PEM block or a credential on the next line is seen as one.
    let flat: Vec<&str> = lines.iter().flat_map(|l| l.split('\n')).collect();
    let kept: Vec<String> = flat
        .iter()
        .filter(|l| !must_withhold(l))
        .map(|l| (*l).to_owned())
        .collect();
    let dropped = flat.len().saturating_sub(kept.len());
    let masked = crate::reads::mask_lines(&kept);
    let withheld = dropped.saturating_add(masked.withheld);
    let mut text = masked.lines.join("\n");
    if withheld > 0 {
        let _written = write!(
            text,
            "\n({withheld} line(s) withheld: they looked like credentials.)"
        );
    }
    (text, withheld)
}

/// How much of each kept answer the handoff carries.
const ANSWER_MAX_CHARS: usize = 2000;

/// The lines about the triage verdict, in the command's words and labelled as such.
fn triage_lines(issue: &Issue) -> Vec<String> {
    match &issue.triage {
        None => vec!["Triage: not triaged.".to_owned()],
        Some(t) => match &t.result {
            TriageResult::Verdict { verdict, reason } => vec![format!(
                "Triage: {}. {} said: {reason} (a judgement of whether it matters, not a reading of the cluster.)",
                verdict.label(),
                t.by
            )],
            TriageResult::NotTriaged { reason } => {
                vec![format!("Triage: not triaged ({reason}).")]
            }
        },
    }
}

/// The kept "Explain more" answers, each labelled as the command's words.
fn explain_lines(issue: &Issue) -> Vec<String> {
    if issue.explain.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![
        String::new(),
        "Questions the user asked, answered by their triage command (its words, not readings of the cluster):"
            .to_owned(),
    ];
    for a in &issue.explain {
        lines.push(format!(
            "Q: {}",
            a.question.split_whitespace().collect::<Vec<_>>().join(" ")
        ));
        let answer: String = a.text.chars().take(ANSWER_MAX_CHARS).collect();
        let mut first = true;
        for line in answer.lines() {
            lines.push(if first {
                format!("A ({}): {line}", a.by)
            } else {
                format!("  {line}")
            });
            first = false;
        }
    }
    lines
}

/// The handoff text for `issue`.
pub fn handoff_text(issue: &Issue) -> String {
    let mut lines = header_lines(issue);
    lines.extend(triage_lines(issue));
    lines.extend(body_lines(issue));
    lines.extend(explain_lines(issue));
    lines.push(String::new());
    lines.push(HANDOFF_CLOSING.to_owned());
    finish(&lines).0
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
        map.insert("triage".to_owned(), json!(triage_word(issue)));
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

/// The triage line of [`issue_json`]: a plain sentence, so the JSON keys stay as they were.
fn triage_word(issue: &Issue) -> String {
    match &issue.triage {
        None => "not triaged".to_owned(),
        Some(t) => match &t.result {
            TriageResult::Verdict { verdict, reason } => {
                format!("{} (the words of {}: {reason})", verdict.label(), t.by)
            }
            TriageResult::NotTriaged { reason } => format!("not triaged ({reason})"),
        },
    }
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
