//! Incidents: findings grouped by an engine rule and carried from detection to close.

use super::{FindingKey, InvestigationUse, Subject, TwinSeverity};
use crate::{AnswerBlock, ContextId, Freshness, Proposal, Source};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::SystemTime;

/// An incident's id: a per-store counter. `Copy`, so `Origin` stays `Copy`. Its words are
/// `INC-0411`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IncidentId(pub u32);

impl IncidentId {
    /// The code on screen, `INC-` and four digits.
    pub fn code(self) -> String {
        format!("INC-{:04}", self.0)
    }
}

impl fmt::Display for IncidentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "INC-{:04}", self.0)
    }
}

/// What the engine concluded without a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoAction {
    /// A restart inside the learned baseline.
    WithinBaseline {
        /// What was compared ("restarts a day").
        measure: String,
        /// The baseline's low end.
        low: i64,
        /// The baseline's high end.
        high: i64,
        /// Days of readings the baseline rests on.
        days: u32,
    },
    /// An investigation said nothing needs doing (its reason is in the diagnosis).
    Investigated,
}

/// Where an incident is (Wave 8 plan, "Transitions"). The mock's "Not investigated" is `New`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncidentState {
    /// Opened by a detector; nobody has pressed Investigate.
    New,
    /// An investigation is running.
    Investigating,
    /// A proposal is waiting for the user.
    ProposalReady,
    /// A runbook says ask first; the question is the engine's.
    WaitingOnYou {
        /// What is being asked.
        question: String,
    },
    /// A fix was applied or a proposal declined; the twin re-checks until this time.
    Monitoring {
        /// When the signal must stay clear until.
        until: SystemTime,
    },
    /// Closed by the engine or the investigation with a recorded reason.
    NoActionNeeded {
        /// Why.
        reason: NoAction,
    },
    /// Closed, then the signal came back inside seven days.
    Reopened,
    /// Closed after the signal stayed clear for an hour.
    Closed,
}

/// The ten kinds of timeline entry the mock draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TimelineKind {
    /// A detector found it.
    Detected,
    /// An investigation ran, or the baseline was compared.
    Investigated,
    /// A proposal was made.
    Proposed,
    /// The user approved it.
    Approved,
    /// The user declined it.
    Declined,
    /// The approved change ran.
    Applied,
    /// The re-check found the signal gone.
    Verified,
    /// The incident closed.
    Closed,
    /// It came back.
    Reopened,
    /// The twin is waiting on a person.
    Waiting,
}

impl TimelineKind {
    /// The word on a timeline row.
    pub fn label(self) -> &'static str {
        match self {
            Self::Detected => "Detected",
            Self::Investigated => "Investigated",
            Self::Proposed => "Proposed",
            Self::Approved => "Approved",
            Self::Declined => "Declined",
            Self::Applied => "Applied",
            Self::Verified => "Verified",
            Self::Closed => "Closed",
            Self::Reopened => "Reopened",
            Self::Waiting => "Waiting",
        }
    }
}

/// One line of the timeline: who did what, when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineEntry {
    /// When.
    pub at: SystemTime,
    /// What kind.
    pub kind: TimelineKind,
    /// Who: the twin, the engine or the user.
    pub who: Subject,
    /// The engine's words.
    pub text: String,
}

/// A diagnosis: the model's text sorted by the engine into cited claims, claims with no source and
/// what could not be established. Every claim cites a read with its freshness (rules A1, A2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnosis {
    /// The blocks, in order.
    pub blocks: Vec<AnswerBlock>,
    /// The least fresh cited source; `None` when nothing is cited. The stale banner comes from it.
    pub oldest: Option<Freshness>,
    /// Every read of the investigation, cited or not.
    pub reads: Vec<Source>,
    /// What it used.
    pub used: InvestigationUse,
    /// The provider host the questions went to.
    pub host: String,
    /// When it was written.
    pub written_at: SystemTime,
}

/// Where a proposal stands against the object it was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProposalStatus {
    /// Ready to review.
    Ready,
    /// The object moved after it was proposed: Approve is off and Investigate again is offered.
    OutOfDate {
        /// What changed, for the user.
        reason: String,
    },
    /// The user declined it, with a reason; the same proposal is suppressed for 24 hours.
    Declined {
        /// The user's reason.
        reason: String,
        /// When.
        at: SystemTime,
    },
}

/// A proposal the twin made: one of Wave 7's closed kinds (the `Proposal`, whose conversation is
/// the investigation's) and where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncidentProposal {
    /// The proposal.
    pub proposal: Proposal,
    /// Where it stands.
    pub status: ProposalStatus,
}

/// A problem the twin carries from detection to close.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incident {
    /// Its id.
    pub id: IncidentId,
    /// `INC-0411`.
    pub code: String,
    /// The engine's title ("payments-gateway crash loops since Helm revision 15").
    pub title: String,
    /// The engine's second line ("payments, 2 of 3 pods crashing").
    pub subtitle: String,
    /// The context.
    pub context: ContextId,
    /// The namespace, when it has one.
    pub namespace: Option<String>,
    /// The maximum severity of its findings.
    pub severity: TwinSeverity,
    /// Where it is.
    pub state: IncidentState,
    /// The findings grouped into it.
    pub findings: Vec<FindingKey>,
    /// When it opened.
    pub opened: SystemTime,
    /// The timeline, oldest first.
    pub timeline: Vec<TimelineEntry>,
    /// The latest diagnosis.
    pub diagnosis: Option<Diagnosis>,
    /// The proposal, if the diagnosis ended in one.
    pub proposal: Option<IncidentProposal>,
    /// The same proposal is not offered again before this time (a decline).
    pub suppressed_until: Option<SystemTime>,
    /// A fix the engine can only describe, because no `ProposalKind` exists for it (Wave 8 O6).
    /// Shown as text with no button.
    pub fix_as_text: Option<String>,
}
