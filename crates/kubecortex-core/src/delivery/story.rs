//! Wave 29: what the Delivery home and the application page say in sentences: issue lines (what
//! happened, what to do, the controller's own text), the operation history with a running one
//! pinned, the per-tool card counts, and the Flux revision chain. Worked out here, never on
//! screen (rule C5). An issue says who found it: the controller, or KubeCortex AI reading the
//! status itself; a reading of ours never becomes a health value.

use super::argo::{ArgoAppDetail, ArgoHistoryEntry, Initiator, OperationPhase};
use super::flux::{FluxDetail, FluxRow};
use super::gitops::{Cell, FluxState, GitOpsItem, GitOpsKind, Urgency};
use super::reported::Reported;
use super::rollouts::{AnalysisPhase, AnalysisState, RolloutRow};
use crate::operators::{ArgoHealth, ArgoSync, FluxReady, RolloutPhase};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// How bad an issue is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IssueLevel {
    /// An operation or apply failed.
    Failed,
    /// A health the controller reports as bad, or a check failing.
    Failing,
    /// Worth a look.
    Warning,
}

impl IssueLevel {
    /// The word on the line.
    pub fn label(self) -> &'static str {
        match self {
            Self::Failed => "Failed",
            Self::Failing => "Failing",
            Self::Warning => "Warning",
        }
    }
}

/// Who found an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FoundBy {
    /// The controller wrote it in the object's status.
    Controller,
    /// KubeCortex AI read the status and drew the conclusion itself ("Found by KubeCortex AI").
    KubeCortex,
}

/// One issue line, with what its side pane shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// How bad.
    pub level: IssueLevel,
    /// One line.
    pub title: String,
    /// The object it is about (`Kind name`), when it names one.
    pub object: Option<String>,
    /// What happened, in a sentence.
    pub what_happened: String,
    /// What to do next.
    pub what_to_do: String,
    /// The controller's own text, shown collapsed.
    pub controller_message: Option<String>,
    /// Who found it.
    pub found_by: FoundBy,
}

/// `ComparisonError` → `Comparison error`: a condition type as words.
fn words_of(kind: &str) -> String {
    let mut out = String::new();
    for (i, c) in kind.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The issues of one Application, worst first, in the order found within a level.
#[expect(
    clippy::too_many_lines,
    reason = "one block per source of an issue, worst first; the order is the point"
)]
pub fn app_issues(detail: &ArgoAppDetail) -> Vec<Issue> {
    let row = &detail.row;
    let mut out = Vec::new();
    let op = detail.operation.as_ref();
    if let Reported::Value(phase @ (OperationPhase::Failed | OperationPhase::Error)) =
        &row.operation_phase
    {
        let retried = match row.operation_retries {
            Some(n) if n > 0 => format!(" after {n} retries"),
            Some(_) | None => String::new(),
        };
        let word = match phase {
            OperationPhase::Error => "ended in an error",
            OperationPhase::Failed
            | OperationPhase::Running
            | OperationPhase::Terminating
            | OperationPhase::Succeeded => "failed",
        };
        out.push(Issue {
            level: IssueLevel::Failed,
            title: "The last sync failed".to_owned(),
            object: Some(format!("Application {}", row.name)),
            what_happened: format!("The last sync {word}{retried}."),
            what_to_do: "Read the controller's message below, fix the cause in Git or in the \
                         cluster, then sync again."
                .to_owned(),
            controller_message: op.and_then(|o| o.message.clone()),
            found_by: FoundBy::Controller,
        });
        if row.sync == Reported::Value(ArgoSync::Synced) {
            out.push(Issue {
                level: IssueLevel::Warning,
                title: "Sync says Synced, but the last sync failed".to_owned(),
                object: Some(format!("Application {}", row.name)),
                what_happened: "The comparison matches Git, yet the last operation did not \
                                finish: a hook or a later step failed after the objects were \
                                applied."
                    .to_owned(),
                what_to_do: "Open Activity for the failed operation before relying on Synced."
                    .to_owned(),
                controller_message: None,
                found_by: FoundBy::KubeCortex,
            });
        }
    }
    for c in &detail.conditions {
        let level = if c.kind.ends_with("Error") {
            IssueLevel::Failed
        } else {
            IssueLevel::Warning
        };
        out.push(Issue {
            level,
            title: words_of(&c.kind),
            object: Some(format!("Application {}", row.name)),
            what_happened: format!("Argo CD reports the condition {}.", c.kind),
            what_to_do: "Read the controller's message below; Argo CD clears the condition when \
                         the cause is gone."
                .to_owned(),
            controller_message: c.message.clone(),
            found_by: FoundBy::Controller,
        });
    }
    for r in &detail.resources {
        let health = match &r.health {
            Reported::Value(h @ (ArgoHealth::Degraded | ArgoHealth::Missing)) => *h,
            Reported::Value(
                ArgoHealth::Healthy
                | ArgoHealth::Progressing
                | ArgoHealth::Suspended
                | ArgoHealth::Unknown,
            )
            | Reported::Unsupported { .. }
            | Reported::Absent => continue,
        };
        let word = super::gitops_view::health_word(health);
        out.push(Issue {
            level: IssueLevel::Failing,
            title: format!("{} is {word}", r.kind),
            object: Some(format!("{} {}", r.kind, r.name)),
            what_happened: format!("Argo CD reports {} {} as {word}.", r.kind, r.name),
            what_to_do: match health {
                ArgoHealth::Missing => "It is in Git but not in the cluster: sync to create it.",
                ArgoHealth::Degraded
                | ArgoHealth::Healthy
                | ArgoHealth::Progressing
                | ArgoHealth::Suspended
                | ArgoHealth::Unknown => "Open it to read its events and pods.",
            }
            .to_owned(),
            controller_message: None,
            found_by: FoundBy::Controller,
        });
    }
    out.sort_by_key(|i| i.level);
    out
}

/// The outcome of one operation in Activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Running now.
    Running,
    /// Being terminated.
    Terminating,
    /// Failed.
    Failed,
    /// Ended in an error.
    Error,
    /// Succeeded (the last operation, not yet in history).
    Succeeded,
    /// A deployment Argo CD kept in `status.history`.
    Deployed,
    /// A phase this version does not know, as reported.
    Unsupported(String),
}

impl Outcome {
    /// The chip's words.
    pub fn label(&self) -> String {
        match self {
            Self::Running => "Running".to_owned(),
            Self::Terminating => "Terminating".to_owned(),
            Self::Failed => "Failed".to_owned(),
            Self::Error => "Error".to_owned(),
            Self::Succeeded => "Succeeded".to_owned(),
            Self::Deployed => "Deployed".to_owned(),
            Self::Unsupported(reason) => reason.clone(),
        }
    }
}

/// One row of an Application's Activity tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationEntry {
    /// Pinned on top: an operation still running.
    pub pinned: bool,
    /// How it ended, or that it runs.
    pub outcome: Outcome,
    /// The revision, when recorded.
    pub revision: Option<String>,
    /// When it started (running) or finished (ended) or was deployed.
    pub at: Option<SystemTime>,
    /// Who asked for it.
    pub by: Initiator,
    /// The history entry id, for Rollback; `None` for the last operation.
    pub history_id: Option<i64>,
    /// Whether this is what runs now (the newest deployment), which a rollback cannot target.
    pub current: bool,
    /// The controller's message, for the last operation.
    pub message: Option<String>,
}

/// The Activity tab: the last operation (pinned while it runs; listed when it failed, since
/// Argo CD keeps only successful deployments in history), then the history, newest first.
pub fn app_activity(detail: &ArgoAppDetail) -> Vec<OperationEntry> {
    let row = &detail.row;
    let mut out = Vec::new();
    if let Some(op) = &detail.operation {
        let outcome = match &op.phase {
            Reported::Value(OperationPhase::Running) => Some(Outcome::Running),
            Reported::Value(OperationPhase::Terminating) => Some(Outcome::Terminating),
            Reported::Value(OperationPhase::Failed) => Some(Outcome::Failed),
            Reported::Value(OperationPhase::Error) => Some(Outcome::Error),
            // A succeeded operation is the newest history entry already.
            Reported::Value(OperationPhase::Succeeded) | Reported::Absent => None,
            Reported::Unsupported { reason } => Some(Outcome::Unsupported(reason.clone())),
        };
        if let Some(outcome) = outcome {
            let pinned = matches!(outcome, Outcome::Running | Outcome::Terminating);
            out.push(OperationEntry {
                pinned,
                at: if pinned {
                    op.started_at
                } else {
                    op.finished_at
                },
                outcome,
                revision: row.git_revision.clone(),
                by: row.operation_by.clone(),
                history_id: None,
                current: false,
                message: op.message.clone(),
            });
        }
    }
    let newest = detail.history.iter().map(|h| h.id).max();
    out.extend(
        detail
            .history
            .iter()
            .map(|h: &ArgoHistoryEntry| OperationEntry {
                pinned: false,
                outcome: Outcome::Deployed,
                revision: h.revision.clone(),
                at: h.deployed_at,
                by: h.initiator.clone(),
                history_id: Some(h.id),
                current: Some(h.id) == newest,
                message: None,
            }),
    );
    out
}

/// One line of the Delivery home's Needs attention list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionLine {
    /// How bad.
    pub level: IssueLevel,
    /// What is wrong, in a few words.
    pub title: String,
    /// The object, as `Kind name`.
    pub object: String,
    /// The tool (`Argo CD`, `Flux`, `Rollouts`).
    pub tool: &'static str,
    /// The object's list key, to open it.
    pub key: String,
    /// The controller's own text, when there is one.
    pub controller_message: Option<String>,
}

/// The Needs attention lines across the tools, worst first, then by tool order and name.
pub fn attention_lines(items: &[GitOpsItem], rollouts: &[RolloutRow]) -> Vec<AttentionLine> {
    let mut out: Vec<AttentionLine> = items
        .iter()
        .filter_map(item_line)
        .chain(rollouts.iter().filter_map(rollout_line))
        .collect();
    out.sort_by_key(|l| l.level);
    out
}

fn item_line(item: &GitOpsItem) -> Option<AttentionLine> {
    let (level, title) = match item.urgency {
        Urgency::Failed => match item.kind {
            GitOpsKind::Application => (IssueLevel::Failed, "Last sync failed".to_owned()),
            GitOpsKind::ApplicationSet => (
                IssueLevel::Failed,
                "Applications could not be generated".to_owned(),
            ),
            GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
                (IssueLevel::Failed, "Apply failed".to_owned())
            }
        },
        Urgency::Degraded => (IssueLevel::Failing, "Health is Degraded".to_owned()),
        Urgency::Missing => (IssueLevel::Failing, "Health is Missing".to_owned()),
        Urgency::OutOfSync => (IssueLevel::Warning, "Out of sync with Git".to_owned()),
        Urgency::Terminating
        | Urgency::Suspended
        | Urgency::Progressing
        | Urgency::Unknown
        | Urgency::Settled => return None,
    };
    Some(AttentionLine {
        level,
        title,
        object: format!("{} {}", item.kind.label(), item.name),
        tool: item.tool().label(),
        key: item.key(),
        controller_message: None,
    })
}

fn rollout_line(r: &RolloutRow) -> Option<AttentionLine> {
    let degraded = r.phase == Reported::Value(RolloutPhase::Degraded);
    let analysis = matches!(
        r.analysis,
        AnalysisState::Phase(AnalysisPhase::Failed | AnalysisPhase::Error)
    );
    let (level, title) = match (degraded, analysis) {
        (true, _) => (IssueLevel::Failing, "Rollout is Degraded".to_owned()),
        (false, true) => (IssueLevel::Failing, "Analysis is failing".to_owned()),
        (false, false) => return None,
    };
    Some(AttentionLine {
        level,
        title,
        object: format!("Rollout {}", r.name),
        tool: "Rollouts",
        key: format!("{}/{}", r.namespace.as_deref().unwrap_or(""), r.name),
        controller_message: r.message.clone(),
    })
}

/// The Argo CD card's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ArgoCard {
    /// Applications (not `ApplicationSets`).
    pub applications: u32,
    /// Sync `OutOfSync`.
    pub out_of_sync: u32,
    /// Health `Degraded`.
    pub degraded: u32,
    /// Last operation failed.
    pub sync_failed: u32,
}

/// The Flux card's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FluxCard {
    /// Kustomizations and `HelmReleases`.
    pub objects: u32,
    /// Failing (Ready `False`, not suspended).
    pub failing: u32,
    /// Suspended.
    pub suspended: u32,
    /// Sources whose Ready is `False`, when the sources were read.
    pub sources_failing: Option<u32>,
}

/// The Rollouts card's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RolloutsCard {
    /// Rollouts.
    pub rollouts: u32,
    /// Paused.
    pub paused: u32,
    /// Analysis failing.
    pub analysis_failing: u32,
}

fn n(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The Argo CD card's counts over the list's items.
pub fn argo_card(items: &[GitOpsItem]) -> ArgoCard {
    let apps: Vec<&GitOpsItem> = items
        .iter()
        .filter(|i| i.kind == GitOpsKind::Application)
        .collect();
    ArgoCard {
        applications: n(apps.len()),
        out_of_sync: n(apps
            .iter()
            .filter(|i| i.sync == Cell::Value(ArgoSync::OutOfSync))
            .count()),
        degraded: n(apps
            .iter()
            .filter(|i| i.health == Cell::Value(ArgoHealth::Degraded))
            .count()),
        sync_failed: n(apps.iter().filter(|i| i.sync_failed).count()),
    }
}

/// The Flux card's counts over the list's items and, when read, the sources.
pub fn flux_card(items: &[GitOpsItem], sources: Option<&[FluxRow]>) -> FluxCard {
    let flux: Vec<&GitOpsItem> = items
        .iter()
        .filter(|i| matches!(i.kind, GitOpsKind::Kustomization | GitOpsKind::HelmRelease))
        .collect();
    FluxCard {
        objects: n(flux.len()),
        failing: n(flux
            .iter()
            .filter(|i| i.flux == Cell::Value(FluxState::Failing))
            .count()),
        suspended: n(flux
            .iter()
            .filter(|i| i.flux == Cell::Value(FluxState::Suspended))
            .count()),
        sources_failing: sources.map(|s| n(s.iter().filter(|r| source_failing(r)).count())),
    }
}

/// Whether a Flux source failed its last fetch (Ready `False`, not suspended).
pub fn source_failing(row: &FluxRow) -> bool {
    !row.suspended && matches!(row.ready, Reported::Value(FluxReady::False { .. }))
}

/// The Rollouts card's counts.
pub fn rollouts_card(rollouts: &[RolloutRow]) -> RolloutsCard {
    RolloutsCard {
        rollouts: n(rollouts.len()),
        paused: n(rollouts
            .iter()
            .filter(|r| RolloutPick::Paused.keeps(r))
            .count()),
        analysis_failing: n(rollouts
            .iter()
            .filter(|r| RolloutPick::AnalysisFailing.keeps(r))
            .count()),
    }
}

/// A number of the Rollouts card that narrows the Rollouts screen to the rows it counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolloutPick {
    /// Paused by someone (`spec.paused`) or waiting at a pause step (`status.phase` Paused).
    Paused,
    /// The current step's analysis run Failed or Errored.
    AnalysisFailing,
}

impl RolloutPick {
    /// Whether `r` is one the card's number counts.
    pub fn keeps(self, r: &RolloutRow) -> bool {
        match self {
            Self::Paused => r.paused || r.phase == Reported::Value(RolloutPhase::Paused),
            Self::AnalysisFailing => matches!(
                r.analysis,
                AnalysisState::Phase(AnalysisPhase::Failed | AnalysisPhase::Error)
            ),
        }
    }

    /// The filter chip's words (the card's label).
    pub fn words(self) -> &'static str {
        match self {
            Self::Paused => "Paused",
            Self::AnalysisFailing => "Analysis failing",
        }
    }
}

/// One Rollouts line of the Delivery home's Recent activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutActivity {
    /// The rollout's namespace.
    pub namespace: Option<String>,
    /// The rollout's name.
    pub name: String,
    /// When it happened.
    pub at: SystemTime,
    /// What happened, in words.
    pub words: String,
}

/// The Rollouts lines of Recent activity, newest first: a paused rollout whose pause records
/// when it began. Nothing else a Rollout reports carries a time, so nothing else is listed.
pub fn rollout_activity(rollouts: &[RolloutRow]) -> Vec<RolloutActivity> {
    let mut lines: Vec<RolloutActivity> = rollouts
        .iter()
        .filter(|r| RolloutPick::Paused.keeps(r))
        .filter_map(|r| {
            let at = r.paused_since?;
            let words = match &r.progress {
                Some(p) if !p.complete => format!("Paused at step {} of {}", p.number, p.total),
                Some(_) | None => "Paused".to_owned(),
            };
            Some(RolloutActivity {
                namespace: r.namespace.clone(),
                name: r.name.clone(),
                at,
                words,
            })
        })
        .collect();
    lines.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then_with(|| a.namespace.cmp(&b.namespace))
            .then_with(|| a.name.cmp(&b.name))
    });
    lines
}

/// A Flux object's revision chain: what its source fetched, what it applied, what it manages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionChain {
    /// The source (`Kind/name`) and the revision it fetched, when the source was read.
    pub fetched: Option<(String, Reported<String>)>,
    /// Whether the source's last fetch failed.
    pub fetch_failing: bool,
    /// The revision the object applied.
    pub applied: Reported<String>,
    /// The revision it tried last, when that differs from the applied one.
    pub attempted: Option<String>,
    /// How many objects it manages (`status.inventory.entries`).
    pub objects: Option<u32>,
}

/// The chain of `detail`, with its source row when the sources were read.
pub fn revision_chain(detail: &FluxDetail, source: Option<&FluxRow>) -> RevisionChain {
    let applied = detail.row.revision.clone();
    let attempted = detail
        .last_attempted_revision
        .clone()
        .filter(|a| applied.value() != Some(a));
    RevisionChain {
        fetched: source.map(|s| {
            (
                format!("{}/{}", s.kind.kind_name(), s.name),
                s.revision.clone(),
            )
        }),
        fetch_failing: source.is_some_and(source_failing),
        applied,
        attempted,
        objects: detail.inventory_count,
    }
}
