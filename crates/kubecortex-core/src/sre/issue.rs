//! Issues: findings grouped by shared cause, with a lifecycle (design sections 2 and 4, Wave 32).
//! Pure data; the engine in `kubecortex_api::sre` makes and changes them. Every enum is closed
//! (rule A3). Nothing here holds a Secret value (rule D7).

use super::{
    ChangeEvent, DetectorKind, ExplainAnswer, Finding, Severity, Triage, TriageBasis, TriageNeed,
    TriageVerdict,
};
use crate::{ContextId, ObjectRef};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// What the findings of an issue share. The design's precedence, first applicable wins: node,
/// missing reference, failing dependency, owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GroupKind {
    /// A node that is down or under pressure.
    Node,
    /// An object that something points at and that does not exist.
    MissingReference,
    /// A dependency that is failing (a Service with no ready pods, an operator condition).
    FailingDependency,
    /// A controlling workload, or the object itself when no owner is known.
    Owner,
}

impl GroupKind {
    /// A stable code, used in the issue's id and the store.
    pub fn code(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::MissingReference => "missing-reference",
            Self::FailingDependency => "failing-dependency",
            Self::Owner => "owner",
        }
    }

    /// The words that say why the findings are one issue.
    pub fn why(self) -> &'static str {
        match self {
            Self::Node => "on the same node",
            Self::MissingReference => "pointing at the same missing object",
            Self::FailingDependency => "depending on the same failing object",
            Self::Owner => "from the same owner",
        }
    }
}

/// The identity of an issue: (context, key kind, key subject) (design, "Grouping precedence").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IssueId(pub String);

impl IssueId {
    /// The id of the issue for `kind` and `subject` in `context`.
    pub fn new(context: &ContextId, kind: GroupKind, subject: &str) -> Self {
        Self(format!("{context}|{}|{subject}", kind.code()))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How long a snooze lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnoozeFor {
    /// One hour.
    Hour,
    /// One day.
    Day,
}

impl SnoozeFor {
    /// The length.
    pub fn duration(self) -> std::time::Duration {
        match self {
            Self::Hour => std::time::Duration::from_hours(1),
            Self::Day => std::time::Duration::from_hours(24),
        }
    }
}

/// Where an issue is in its life.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssueState {
    /// Findings hold.
    Open,
    /// Every finding has been gone for the quiet period, since this time.
    Cleared {
        /// When the quiet period ended.
        since: SystemTime,
    },
    /// The user dismissed it. Stays dismissed while its findings continue.
    Dismissed {
        /// When.
        at: SystemTime,
        /// The user's reason, when given.
        reason: Option<String>,
    },
    /// Hidden until the time; then open again if findings still hold.
    Snoozed {
        /// When the snooze ends.
        until: SystemTime,
    },
    /// Every remaining finding is covered by a mute rule.
    Muted,
}

/// An MCP client picking a sent issue up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedUp {
    /// The client's name as registered.
    pub client: String,
    /// When it read the issue.
    pub at: SystemTime,
}

/// "Send to AI" was pressed: the issue is in the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentMark {
    /// When it was put in the outbox.
    pub at: SystemTime,
    /// The first client that read it afterwards, if any.
    pub picked_up: Option<PickedUp>,
    /// What the app knows about pushing it into a Claude Code session (Wave 35). Not saved:
    /// it describes this run's connections, so after a restart it is `None` ("not pushed this
    /// run"), never an old claim.
    #[serde(skip)]
    pub push: Option<ChannelPush>,
}

/// What the app can say about pushing a sent issue as a Claude Code channel event
/// (`notifications/claude/channel`). Claude Code does not acknowledge channel events, and drops
/// them silently when the session did not load the server as a channel, so there is no
/// "delivered" and no "not supported by the client": the only evidence a tool received the
/// issue is [`SentMark::picked_up`] (rule A1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelPush {
    /// This platform has no MCP server to push from.
    Unsupported {
        /// Why.
        reason: String,
    },
    /// Nothing was pushed, and why: the issue is not in the outbox, its context is not exposed,
    /// or the app is locked.
    Withheld {
        /// Why.
        reason: String,
    },
    /// Push is off: no client has it on, or the open sessions started before it was turned on.
    Off {
        /// Why.
        reason: String,
    },
    /// Push is on, but no session of a client with it on is connected. The issue stays in the
    /// outbox for the AI tool to ask for.
    NoSession,
    /// Handed to a session; the write has not been seen yet.
    Queued,
    /// The line was written to the app's connection with the client's bridge. Claude Code does
    /// not acknowledge it, so this is not "delivered".
    Written {
        /// The client's registered name.
        client: String,
        /// When it was written.
        at: SystemTime,
    },
    /// The hand-over or the write failed.
    Failed {
        /// Why.
        reason: String,
    },
}

impl ChannelPush {
    /// How much this outcome says about a push: a written line outranks a failure, which
    /// outranks a refusal; a queued hand-over says least, so whatever the session saw replaces it.
    #[must_use]
    pub fn rank(&self) -> u8 {
        match self {
            Self::Written { .. } => 3,
            Self::Failed { .. } => 2,
            Self::Unsupported { .. }
            | Self::Withheld { .. }
            | Self::Off { .. }
            | Self::NoSession => 1,
            Self::Queued => 0,
        }
    }
}

/// What the "What changed before" list says. A source that was not recorded is not "nothing
/// changed" (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhatChanged {
    /// Changes found in the window before the first finding, oldest first.
    Recorded(Vec<ChangeEvent>),
    /// Sources were read and nothing changed in the window.
    NothingInWindow,
    /// No change source was read.
    NotRecorded {
        /// Why.
        reason: String,
    },
}

/// A rule: this detector is not wanted in this scope ("Mute this kind here").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuteRule {
    /// The context.
    pub context: ContextId,
    /// The detector.
    pub detector: DetectorKind,
    /// Where.
    pub scope: MuteScope,
}

/// Where a mute applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MuteScope {
    /// Every object in the namespace.
    Namespace(String),
    /// The objects the issue's key owner controls (matched by the issue's subject text).
    Owner(String),
}

/// Findings that share a cause, with the user's handling of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// Its identity.
    pub id: IssueId,
    /// The context.
    pub context: ContextId,
    /// What the findings share.
    pub kind: GroupKind,
    /// The shared thing as text (a node name, `ConfigMap ns/name`, an owner).
    pub subject: String,
    /// One line, built by the engine from the findings (engine text, never a model's).
    pub title: String,
    /// The greatest severity of its findings.
    pub severity: Severity,
    /// The findings now holding, sorted by severity then key.
    pub findings: Vec<Finding>,
    /// The namespace, when every finding shares one.
    pub namespace: Option<String>,
    /// When its first finding was first seen.
    pub first_seen: SystemTime,
    /// When any finding was last seen.
    pub last_seen: SystemTime,
    /// Where it is in its life.
    pub state: IssueState,
    /// When the findings were first not seen on a run, while they stay unseen; `None` while seen.
    pub absent_since: Option<SystemTime>,
    /// How many times it came back after clearing.
    pub reopened: u32,
    /// When the user last looked (marked seen); `None` if never.
    pub seen_at: Option<SystemTime>,
    /// Findings muted by rule, not counted above.
    pub muted_findings: u32,
    /// In the outbox, and picked up.
    pub sent: Option<SentMark>,
    /// What changed before.
    pub changes: WhatChanged,
    /// The last triage attempt (Wave 33); `None` when none was made. Files written before it
    /// read as `None`.
    #[serde(default)]
    pub triage: Option<Triage>,
    /// The "Explain more" answers, oldest first (Wave 33).
    #[serde(default)]
    pub explain: Vec<ExplainAnswer>,
}

impl Issue {
    /// The issue as a triage brief sees it: what "worsened" is measured against.
    pub fn basis(&self) -> TriageBasis {
        let mut detectors: Vec<DetectorKind> = self.findings.iter().map(|f| f.detector).collect();
        detectors.sort();
        detectors.dedup();
        TriageBasis {
            severity: self.severity,
            detectors,
            findings: u32::try_from(self.findings.len()).unwrap_or(u32::MAX),
        }
    }

    /// The verdict, when the last attempt produced one.
    pub fn verdict(&self) -> Option<TriageVerdict> {
        match &self.triage.as_ref()?.result {
            super::TriageResult::Verdict { verdict, .. } => Some(*verdict),
            super::TriageResult::NotTriaged { .. } => None,
        }
    }

    /// Whether the issue is due for triage by itself: never attempted, or worse since the last
    /// attempt (design, "Manual triage and limits": a worsened issue is re-triaged once).
    pub fn triage_need(&self) -> TriageNeed {
        match &self.triage {
            None => TriageNeed::Never,
            Some(t) if t.basis.worsened_by(&self.basis()) => TriageNeed::Worsened,
            Some(_) => TriageNeed::UpToDate,
        }
    }

    /// Whether the user has not looked since something happened: never seen, or a finding first
    /// seen after the last look ("new since you last looked").
    pub fn is_new(&self) -> bool {
        match self.seen_at {
            None => true,
            Some(seen) => self.findings.iter().any(|f| f.first_seen > seen),
        }
    }

    /// Findings first seen after the last look; all of them when never seen.
    pub fn new_findings(&self) -> usize {
        match self.seen_at {
            None => self.findings.len(),
            Some(seen) => self.findings.iter().filter(|f| f.first_seen > seen).count(),
        }
    }

    /// The objects its findings are about, sorted and deduplicated.
    pub fn objects(&self) -> Vec<ObjectRef> {
        let mut v: Vec<ObjectRef> = self.findings.iter().map(|f| f.object.clone()).collect();
        v.sort_by(|a, b| {
            (&a.namespace, a.kind.as_str(), &a.name).cmp(&(&b.namespace, b.kind.as_str(), &b.name))
        });
        v.dedup();
        v
    }
}
