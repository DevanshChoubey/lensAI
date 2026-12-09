//! The issue pane's sentences (Wave 34, slice B): the sent and push lines, the summary, Why it
//! matters, the evidence readings and freshness, What changed before, Explain more and the state
//! of an issue that is no longer open. Each says what the engine recorded and nothing more (rule
//! A1): no cause the engine did not find, no "delivered", no time it does not hold.
//!
//! provenance: derived: `design/mock/index.html` `sreDetail`, `sreEvFresh` and the actions
//! `sresend`, `sredismiss`, `sresnooze`, `sremute`, `sreask`, `srestopask` (2026-12-09), worded to
//! the engine where the mock says more than it does (`docs/plans/wave-34.md` item 4 and 5).

use crate::shell::{ClockZone, format_hms};
use kubecortex_api::sre::triage::service::{StatusReport, TriageStatus};
use kubecortex_core::Freshness;
use kubecortex_core::sre::{
    ChangeEvent, ChannelPush, Finding, Issue, IssueState, MuteRule, MuteScope, Reading,
    ReadingUnit, ReadingValue, SentMark, TriageResult, WhatChanged,
};
use std::time::SystemTime;

/// The look of a freshness chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Green.
    Ok,
    /// Amber.
    Warn,
    /// Blue.
    Info,
    /// Grey.
    Idle,
}

/// The footnote under What changed before, whatever it holds.
pub(crate) const NO_VALUES: &str =
    "Values of env vars, Secrets and ConfigMaps are never shown here or sent.";

/// What "What the AI tool gets" says above the brief.
pub(crate) const BRIEF_LEAD: &str = "The masked brief a triage command is given, built from \
    the facts on this page: the title, severity, state, context and namespace, when it was first \
    and last seen, the evidence with its readings, and What changed before. Never Secret values, \
    ConfigMap values, env var values, Helm values or tokens.";

/// The issue's own words under Summary: how many findings, what they share, when it was first seen.
pub(crate) fn summary(issue: &Issue, now: SystemTime, zone: ClockZone) -> String {
    format!(
        "{} {}: {}. First seen {}, {} ago.",
        super::issue::findings_words(issue.findings.len()),
        issue.kind.why(),
        issue.subject,
        format_hms(issue.first_seen, zone),
        super::issue::age_words(issue, now),
    )
}

/// The chip and line about the outbox: "In the outbox" until a client read it, then "Picked up".
pub(crate) fn sent_chip(sent: &SentMark) -> (Tone, &'static str) {
    match sent.picked_up {
        Some(_) => (Tone::Ok, "Picked up"),
        None => (Tone::Info, "In the outbox"),
    }
}

/// "Sent at hh:mm:ss. Waiting in the outbox; ..." (the mock's `sent=waiting|picked`).
pub(crate) fn sent_line(sent: &SentMark, zone: ClockZone) -> String {
    let at = format_hms(sent.at, zone);
    match &sent.picked_up {
        None => format!(
            "Sent at {at}. Waiting in the outbox; no AI tool has picked it up yet. Ask your AI \
             tool for KubeCortex issues, or run its issue prompt (in Claude Code, \
             /kubecortex:issue)."
        ),
        Some(p) => format!(
            "Sent at {at}. Waiting in the outbox; picked up by the client \"{}\" at {}. That \
             client reads the cluster through the kubecortex tools; anything it proposes comes \
             back to you to confirm.",
            p.client,
            format_hms(p.at, zone)
        ),
    }
}

/// What the app knows about pushing the sent issue into a session (Wave 35), over every outcome
/// and none. Never "delivered": Claude Code does not acknowledge channel events.
pub(crate) fn push_line(push: Option<&ChannelPush>, zone: ClockZone) -> String {
    let Some(push) = push else {
        return "Not pushed in this run: ask your AI tool for KubeCortex issues, or run its issue \
                prompt (in Claude Code, /kubecortex:issue)."
            .to_owned();
    };
    match push {
        ChannelPush::Written { client, at } => format!(
            "Written to {client}'s session connection at {}. Claude Code does not acknowledge \
             channel events, so this is not a confirmation that it arrived.",
            format_hms(*at, zone)
        ),
        ChannelPush::Queued => "Handed to a session; the write has not been seen yet.".to_owned(),
        ChannelPush::NoSession => {
            "Push is on, but no session is connected; ask your AI tool for KubeCortex issues."
                .to_owned()
        }
        ChannelPush::Off { reason } => format!("Push is off: {}.", bare(reason)),
        ChannelPush::Withheld { reason } => format!("Not pushed: {}.", bare(reason)),
        ChannelPush::Unsupported { reason } => {
            format!("Push is not available here: {}.", bare(reason))
        }
        ChannelPush::Failed { reason } => format!("The push failed: {}.", bare(reason)),
    }
}

/// The hint under the actions before the issue is sent.
pub(crate) fn send_hint(mcp_listening: bool) -> &'static str {
    if mcp_listening {
        "Send to AI puts this issue in the MCP server's outbox. Your AI tool picks it up from \
         there; nothing is sent anywhere else."
    } else {
        "The MCP server is not running. Send to AI starts it, then puts this issue in its outbox."
    }
}

/// The note on a protected context (the mock's `prodNote`), and the exposure line on any context
/// that MCP clients cannot see (`mcp/issues.rs` lists only issues on exposed contexts).
pub(crate) fn context_note(name: &str, protected: bool, exposed: bool) -> Option<String> {
    let hidden = (!exposed).then(|| {
        format!(
            "{name} is not ticked under MCP server > Contexts, so AI tools cannot see this \
             issue or read the cluster until you tick it."
        )
    });
    let prod = protected.then(|| {
        format!(
            "{name} is protected. The actions are the same: over MCP an AI tool can only read \
             and propose, and a proposal on this context becomes a pull request draft, never a \
             change applied from here."
        )
    });
    match (prod, hidden) {
        (Some(p), Some(h)) => Some(format!("{p} {h}")),
        (Some(p), None) => Some(format!("{p} It is ticked under MCP server > Contexts.")),
        (None, Some(h)) => Some(h),
        (None, None) => None,
    }
}

/// The line on an issue that is not open, saying what it is and what still works. `None` when
/// it is open.
pub(crate) fn state_line(state: &IssueState, zone: ClockZone) -> Option<String> {
    match state {
        IssueState::Open => None,
        IssueState::Snoozed { until } => Some(format!(
            "Snoozed until {}; then it opens again if its findings still hold. Send, Triage now \
             and Snooze are for open issues.",
            format_hms(*until, zone)
        )),
        IssueState::Dismissed { at, reason } => Some(format!(
            "Dismissed at {}{}. It stays dismissed while its findings hold; if they clear and \
             come back later, it opens again.",
            format_hms(*at, zone),
            reason
                .as_ref()
                .map_or(String::new(), |r| format!(": \"{r}\""))
        )),
        IssueState::Cleared { since } => Some(format!(
            "Cleared at {}: its findings were gone for the quiet period. It opens again if they \
             come back.",
            format_hms(*since, zone)
        )),
        IssueState::Muted => Some(
            "Muted: every remaining finding is covered by a mute rule. It opens again when a \
             finding no rule covers holds."
                .to_owned(),
        ),
    }
}

/// The "Why it matters" heading: labelled with the name on the stored triage record when it holds
/// a verdict (never the current setting).
pub(crate) fn why_heading(issue: &Issue) -> String {
    match issue.triage.as_ref().map(|t| (&t.result, &t.by)) {
        Some((TriageResult::Verdict { .. }, by)) => format!("Why it matters, says {by}"),
        Some((TriageResult::NotTriaged { .. }, _)) | None => "Why it matters".to_owned(),
    }
}

/// The lines under "Why it matters": the verdict's reason and who said it, or why there is none.
pub(crate) fn why_lines(issue: &Issue, triage: &StatusReport, zone: ClockZone) -> Vec<String> {
    let recorded = issue.triage.as_ref().map(|t| match &t.result {
        TriageResult::Verdict { reason, .. } => Ok((reason, &t.by, t.at)),
        TriageResult::NotTriaged { reason } => Err(reason.clone()),
    });
    let reason = match recorded {
        Some(Ok((reason, by, at))) => {
            return vec![
                reason.clone(),
                format!(
                    "{by}'s words, {}. It read the masked brief only; the readings below are \
                     KubeCortex AI's, not its.",
                    format_hms(at, zone)
                ),
            ];
        }
        Some(Err(reason)) => reason,
        None => status_reason(&triage.status),
    };
    let more = match &triage.status {
        TriageStatus::LimitReached { .. } => {
            " Triage now asks again; over the limit it waits for the next free run."
        }
        TriageStatus::NotSet => " Choose a triage command in Settings > SRE agent to rank issues.",
        TriageStatus::Failed { .. } => " See the details on the SRE agent page.",
        TriageStatus::Off | TriageStatus::On => "",
    };
    vec![
        format!("Not triaged: {}.{more}", bare(&reason)),
        "The issue is real either way: it came from detectors that run no model.".to_owned(),
    ]
}

fn status_reason(status: &TriageStatus) -> String {
    match status {
        TriageStatus::NotSet => "no triage command set".to_owned(),
        TriageStatus::Off => "triage automatically is off".to_owned(),
        TriageStatus::LimitReached { .. } => "hourly limit reached".to_owned(),
        TriageStatus::Failed { reason } => format!("the triage command failed: {}", bare(reason)),
        TriageStatus::On => "it has not been triaged yet".to_owned(),
    }
}

/// "Crash loop · Pod alpha-0": the detector and the object of one finding.
pub(crate) fn finding_title(f: &Finding) -> String {
    format!(
        "{} · {} {}",
        f.detector.label(),
        f.object.kind.as_str(),
        f.object.name
    )
}

/// One reading, "restarts: 5", with the units the handoff and the brief use.
pub(crate) fn reading_text(r: &Reading, zone: ClockZone) -> String {
    let suffix = match r.unit {
        ReadingUnit::Count | ReadingUnit::None => "",
        ReadingUnit::Seconds => " s",
        ReadingUnit::Bytes => " B",
        ReadingUnit::Days => " days",
    };
    let value = match &r.value {
        ReadingValue::Int(i) => format!("{i}{suffix}"),
        ReadingValue::Text(t) => t.clone(),
        ReadingValue::Time(t) => format_hms(*t, zone),
    };
    format!("{}: {value}", r.what)
}

/// The freshness chip of one finding. While the agent is paused nothing is refreshed, whatever
/// the finding last said. Live and paused show when it was read; Stale and Snapshot their own time.
pub(crate) fn freshness(f: &Finding, paused: bool, zone: ClockZone) -> (Tone, String) {
    let read = format_hms(f.checked_at, zone);
    if paused {
        return (Tone::Idle, format!("Read {read}, not refreshed"));
    }
    match f.freshness {
        Freshness::Live => (Tone::Ok, format!("Live, read {read}")),
        Freshness::Snapshot { at } => (Tone::Idle, format!("Snapshot {}", format_hms(at, zone))),
        Freshness::Stale { since } => (
            Tone::Warn,
            format!("Stale since {}", format_hms(since, zone)),
        ),
    }
}

/// What changed before: rows (time, what, revision) and the sentence under or instead of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Changes {
    /// The recorded changes, oldest first.
    pub(crate) rows: Vec<(String, String, Option<String>)>,
    /// The sentence: what the rows cover, or that nothing changed, or that nothing was recorded.
    pub(crate) sentence: String,
}

fn change_row(c: &ChangeEvent, zone: ClockZone) -> (String, String, Option<String>) {
    let what = if c.name.is_empty() {
        format!(
            "{} {} {}",
            c.source.label(),
            c.subject.kind.as_str(),
            c.subject.name
        )
    } else {
        format!("{} {}", c.source.label(), c.name)
    };
    (
        format_hms(c.at, zone),
        what,
        c.revision.as_ref().map(|r| format!("revision {r}")),
    )
}

/// The three cases of What changed before, each in its own words. `lookback` is the engine's
/// "What changed before looks back" figure ("15 minutes").
pub(crate) fn changes(issue: &Issue, lookback: Option<&str>, zone: ClockZone) -> Changes {
    let first = format_hms(issue.first_seen, zone);
    let window = lookback.map_or_else(|| "the window".to_owned(), |span| format!("the {span}"));
    match &issue.changes {
        WhatChanged::Recorded(events) => Changes {
            rows: events.iter().map(|c| change_row(c, zone)).collect(),
            sentence: format!(
                "Rollouts, Helm revisions, Argo CD and Flux syncs and spec changes to the cited \
                 objects in {window} before {first}."
            ),
        },
        WhatChanged::NothingInWindow => Changes {
            rows: Vec::new(),
            sentence: format!(
                "Nothing changed on the cited objects in {window} before {first}: no rollout, \
                 Helm revision, sync or spec change."
            ),
        },
        WhatChanged::NotRecorded { reason } => Changes {
            rows: Vec::new(),
            sentence: format!(
                "Not recorded: {}. This is not the same as nothing having changed.",
                bare(reason)
            ),
        },
    }
}

/// The label under a kept answer.
pub(crate) fn answer_label(by: &str, at: SystemTime, zone: ClockZone) -> String {
    format!(
        "{by}'s answer at {}. Kept on this issue and sent with it.",
        format_hms(at, zone)
    )
}

/// The hint beside Ask: what it runs, from the chosen command's name.
pub(crate) fn ask_hint(command: Option<&str>) -> String {
    command.map_or_else(
        || "No triage command is set; choose one in Settings > SRE agent.".to_owned(),
        |name| format!("Runs {name} on this issue's masked brief and your question."),
    )
}

/// The detector and where a mute rule applies, in words (the mute dialog's facts).
pub(crate) fn mute_facts(rule: &MuteRule, issue: &Issue) -> (String, String) {
    let place = match &rule.scope {
        MuteScope::Namespace(ns) => format!("{} / namespace {ns}", rule.context.as_str()),
        MuteScope::Owner(owner) => format!(
            "{} / {} / {owner}",
            rule.context.as_str(),
            super::issue::namespace_words(issue)
        ),
    };
    (rule.detector.label().to_owned(), place)
}

/// The engine's reason without a closing full stop, so a sentence can end it.
fn bare(reason: &str) -> &str {
    reason.trim().trim_end_matches('.')
}

#[cfg(test)]
#[path = "issue_words_tests.rs"]
mod tests;
