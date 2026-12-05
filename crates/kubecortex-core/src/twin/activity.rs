//! The activity log and the approval records: everything the twin read, proposed and did, with
//! times and who. No secret value is ever in an entry (rule D7). The shapes are the ones Wave 9's
//! `AuditEntry` and `ApprovalRequest` extend.

use super::IncidentId;
use crate::{ContextId, Origin, ProposalId};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Who did something. Desktop has no caller identity: `Local` is the person at the keyboard.
/// Wave 9 adds a `Caller` variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Subject {
    /// The twin (a detector, the runner or an investigation the user started).
    Twin,
    /// The engine without a model (a baseline check, a verification).
    Engine,
    /// The person using the app.
    Local,
}

impl Subject {
    /// "the twin", "the engine" or "you".
    pub fn label(self) -> &'static str {
        match self {
            Self::Twin => "the twin",
            Self::Engine => "the engine",
            Self::Local => "you",
        }
    }
}

/// What kind of thing an activity entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ActivityKind {
    /// A read through `kubecortex-api`.
    Read,
    /// A proposal.
    Proposed,
    /// Something done (a closure, an applied change).
    Did,
    /// Something refused or not started, with the reason.
    Skipped,
    /// A note (a finding opened, an incident reopened).
    Noted,
}

impl ActivityKind {
    /// The word in the log's kind column.
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "Read",
            Self::Proposed => "Proposed",
            Self::Did => "Did",
            Self::Skipped => "Skipped",
            Self::Noted => "Noted",
        }
    }
}

/// One line of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityEntry {
    /// When.
    pub at: SystemTime,
    /// Who.
    pub who: Subject,
    /// What kind.
    pub kind: ActivityKind,
    /// The context.
    pub context: ContextId,
    /// The incident it is about, if any.
    pub incident: Option<IncidentId>,
    /// The engine's words. Never a secret value.
    pub text: String,
}

/// Which entries to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    /// Only this kind.
    pub kind: Option<ActivityKind>,
    /// Only this incident.
    pub incident: Option<IncidentId>,
}

/// What an approval was bound to (rule A5): the context, namespace and the object version or Helm
/// revision the confirmation was for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundTo {
    /// The context.
    pub context: ContextId,
    /// The namespace, when it has one.
    pub namespace: Option<String>,
    /// The resource version or Helm revision, as text; `None` when the object has neither.
    pub version: Option<String>,
}

/// The user's decision on a proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    /// Approved: the normal confirmation was passed.
    Approved,
    /// Declined, with the user's reason.
    Declined {
        /// Why.
        reason: String,
    },
}

/// A decision, written by the same functions for the desktop and (later) the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRecord {
    /// A per-store counter.
    pub id: u64,
    /// The incident.
    pub incident: IncidentId,
    /// The proposal.
    pub proposal: ProposalId,
    /// Who asked for it: `Origin::Twin`.
    pub origin: Origin,
    /// Who decided.
    pub decided_by: Subject,
    /// What they decided.
    pub decision: Decision,
    /// What it was bound to.
    pub bound: BoundTo,
    /// When.
    pub at: SystemTime,
    /// What came of it, in the engine's words (the outcome of the change, or nothing for a decline).
    pub result: Option<String>,
}
