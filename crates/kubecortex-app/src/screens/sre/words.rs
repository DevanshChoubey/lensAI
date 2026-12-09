//! The SRE agent's lines in words (Wave 34): the status line, the compact triage line, the
//! coverage figure, the sidebar's amber reason and the store note. Each says what the engine
//! reported and nothing more (rule A1): no "Running" without a recorded pass, no time the engine
//! does not know.
//!
//! provenance: derived: `docs/plans/wave-34.md` "What I found reading the code" item 1 (the four
//! status sentences) and `design/mock/index.html` `sreStatusLine`, `sreTriageLine`,
//! `sreProblemWord` (2026-12-09).

use super::model::{Group, GroupRows};
use crate::shell::{ClockZone, LineKind, format_hms};
use kubecortex_api::sre::triage::service::{StatusReport, TriageStatus};
use kubecortex_api::{SreAgentStatus, SreCoverage, SreRun};
use kubecortex_core::ContextId;

/// A line of the `.tide` style: its look, the bold lead and the words after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// The rule's look (live, snapshot, stale, down).
    pub(crate) kind: LineKind,
    /// The bold words.
    pub(crate) lead: String,
    /// The plain words after them.
    pub(crate) rest: String,
}

impl Line {
    /// Lead and rest as one string (the accessible name).
    pub(crate) fn full(&self) -> String {
        format!("{}{}", self.lead, self.rest)
    }
}

fn names(watched: &[ContextId]) -> String {
    watched
        .iter()
        .map(ContextId::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The status line: off, paused, on with no pass yet, or running since a recorded pass.
pub(crate) fn status_line(status: &SreAgentStatus, triage: &StatusReport, zone: ClockZone) -> Line {
    let line = |kind, lead: &str, rest: String| Line {
        kind,
        lead: lead.to_owned(),
        rest,
    };
    match status.run {
        SreRun::Off => line(
            LineKind::Snapshot,
            "Off",
            ". Nothing is watched and nothing is triaged.".to_owned(),
        ),
        SreRun::Paused { at } => line(
            LineKind::Snapshot,
            "Paused",
            format!(
                " by you at {}. Nothing below is current; it is what the agent saw then.",
                format_hms(at, zone)
            ),
        ),
        SreRun::On if status.watched.is_empty() => line(
            LineKind::Snapshot,
            "On",
            ", but no context is watched.".to_owned(),
        ),
        SreRun::On => match status.last_pass {
            None => line(
                LineKind::Snapshot,
                "On",
                format!(
                    ", watching {}. No detection pass has finished in this run.",
                    names(&status.watched)
                ),
            ),
            Some(pass) => {
                let triaged = triage
                    .last_triage
                    .as_ref()
                    .map_or(String::new(), |(at, by)| {
                        format!(" Last triage {} by {by}.", format_hms(*at, zone))
                    });
                line(
                    LineKind::Live,
                    "Running",
                    format!(
                        ", watching {}. Last pass {}.{triaged}",
                        names(&status.watched),
                        format_hms(pass, zone)
                    ),
                )
            }
        },
    }
}

/// The coverage figure and, when something did not run fully, the button's word: "Coverage: 21 of
/// 24 detectors run" and "Why not 24". The numbers are the engine's.
pub(crate) fn coverage(coverage: &SreCoverage) -> (String, Option<String>) {
    let words = format!(
        "Coverage: {} of {} detectors run",
        coverage.ran, coverage.of
    );
    let button = if coverage.ran < coverage.of {
        Some(format!("Why not {}", coverage.of))
    } else if !coverage.gaps.is_empty() || !coverage.waiting.is_empty() {
        Some("Details".to_owned())
    } else {
        None
    };
    (words, button)
}

/// What the triage line's button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TriageAct {
    /// Opens a dialog with the engine's reason.
    Details,
}

/// The compact line when triage cannot run, shown only while the agent is on (the mock draws it
/// only then). `not_triaged` says whether an open issue has no verdict: "off" is worth a line
/// only then. Never a banner.
pub(crate) fn triage_line(
    status: &SreAgentStatus,
    triage: &StatusReport,
    not_triaged: bool,
) -> Option<(Line, Option<TriageAct>)> {
    if status.run != SreRun::On {
        return None;
    }
    let line = |kind, lead: &str, rest: String| Line {
        kind,
        lead: lead.to_owned(),
        rest,
    };
    match &triage.status {
        TriageStatus::On => None,
        TriageStatus::Off => not_triaged.then(|| {
            let line = line(
                LineKind::Snapshot,
                "Triage automatically is off.",
                " New issues stay Not triaged until one is triaged by hand.".to_owned(),
            );
            (line, None)
        }),
        TriageStatus::NotSet => Some((
            line(
                LineKind::Snapshot,
                "No triage command set.",
                " Issues are found and grouped, not ranked.".to_owned(),
            ),
            None,
        )),
        TriageStatus::LimitReached { queued, .. } => Some((
            line(
                LineKind::Stale,
                "Hourly limit reached:",
                format!(" {}.", waiting(*queued)),
            ),
            Some(TriageAct::Details),
        )),
        TriageStatus::Failed { reason } => Some((
            line(
                LineKind::Down,
                "Triage command failed:",
                format!(" {reason}."),
            ),
            Some(TriageAct::Details),
        )),
    }
}

/// Whether the triage line also offers Settings: when the cure is a choice made there (choose a
/// command, turn Triage automatically on, or change a command that failed).
pub(crate) fn triage_settings(status: &TriageStatus) -> bool {
    match status {
        TriageStatus::NotSet | TriageStatus::Off | TriageStatus::Failed { .. } => true,
        TriageStatus::LimitReached { .. } | TriageStatus::On => false,
    }
}

fn waiting(queued: usize) -> String {
    match queued {
        1 => "1 issue waits for a free run".to_owned(),
        n => format!("{n} issues wait for a free run"),
    }
}

/// The Details dialog of the triage line: a title and the engine's words, one per line.
pub(crate) fn triage_details(triage: &StatusReport, zone: ClockZone) -> (String, Vec<String>) {
    let command = triage.command.as_ref().map(|c| format!("Command: {c}."));
    let last = triage.last_triage.as_ref().map(|(at, by)| {
        format!(
            "Last triage that worked: {} by {by}.",
            format_hms(*at, zone)
        )
    });
    let (title, mut lines) = match &triage.status {
        TriageStatus::Failed { reason } => (
            "Triage command failed".to_owned(),
            vec![format!("The last run failed: {reason}.")],
        ),
        TriageStatus::LimitReached { next_slot, queued } => {
            let when = next_slot.map_or_else(
                || "When a run frees up is not known yet.".to_owned(),
                |at| format!("The next run frees up at {}.", format_hms(at, zone)),
            );
            (
                "Hourly limit reached".to_owned(),
                vec![format!("{}.", waiting(*queued)), when],
            )
        }
        TriageStatus::NotSet => (
            "No triage command set".to_owned(),
            vec!["Issues are found and grouped, not ranked.".to_owned()],
        ),
        TriageStatus::Off => (
            "Triage automatically is off".to_owned(),
            vec!["New issues stay Not triaged.".to_owned()],
        ),
        TriageStatus::On => (
            "Triage runs by itself".to_owned(),
            vec![waiting(triage.queued) + "."],
        ),
    };
    lines.extend(command);
    lines.extend(last);
    (title, lines)
}

/// Why the sidebar's entry gets an amber dot: paused, or triage cannot run (not set, limit,
/// failed). Triage merely off is a choice, not a problem (the mock's `sreAmber`). With the agent
/// off there is nothing to warn about.
pub(crate) fn warn(
    status: &SreAgentStatus,
    triage: &StatusReport,
    zone: ClockZone,
) -> Option<String> {
    let paused = match status.run {
        SreRun::Off => return None,
        SreRun::Paused { at } => Some(format!("paused by you at {}", format_hms(at, zone))),
        SreRun::On => None,
    };
    let problem = match &triage.status {
        TriageStatus::NotSet => Some("no triage command set".to_owned()),
        TriageStatus::LimitReached { .. } => Some("triage hourly limit reached".to_owned()),
        TriageStatus::Failed { reason } => Some(format!("triage command failed: {reason}")),
        TriageStatus::Off | TriageStatus::On => None,
    };
    let parts: Vec<String> = paused.into_iter().chain(problem).collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// A group's heading. The Not triaged group whose rows hold no triage record says why triage is
/// not running when the status explains it (the mock's `SRE_NT`: not set, off); otherwise the
/// group's own heading, with the reason its records share.
pub(crate) fn group_heading(group: &GroupRows<'_>, status: &TriageStatus) -> String {
    let unrecorded = group.group == Group::NotTriaged
        && group.note.is_none()
        && group.rows.iter().all(|i| i.triage.is_none());
    let why = match status {
        TriageStatus::NotSet => Some("no triage command set"),
        TriageStatus::Off => Some("triage automatically is off"),
        TriageStatus::Failed { .. } | TriageStatus::LimitReached { .. } | TriageStatus::On => None,
    };
    match why {
        Some(why) if unrecorded => {
            format!("{}, {} \u{b7} {why}", group.group.label(), group.rows.len())
        }
        Some(_) | None => group.heading(),
    }
}

/// The sidebar's red count's words: "3 issues need attention".
pub(crate) fn attention_of(count: usize) -> &'static str {
    if count == 1 {
        "issue needs attention"
    } else {
        "issues need attention"
    }
}

/// One compact line when the agent's files could not be read or saved; `None` when they could.
pub(crate) fn store_line(notes: &[String]) -> Option<String> {
    (!notes.is_empty()).then(|| {
        format!(
            "The agent's files could not be read or saved: {}",
            notes.join("; ")
        )
    })
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
