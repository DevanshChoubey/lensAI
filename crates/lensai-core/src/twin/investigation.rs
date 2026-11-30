//! Investigations: the one place a model is used, and only when the user presses a button
//! (rule D6).

use super::IncidentId;
use crate::{AssistantError, ContextId, ReadStep};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// What one investigation used. `tokens` is `None` when the provider did not report usage, which
/// the meter then says ("not reported"); the other limits still bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InvestigationUse {
    /// Tool calls made.
    pub tool_calls: u32,
    /// Seconds from press to answer.
    pub seconds: u32,
    /// Model tokens, when the provider reports them.
    pub tokens: Option<u64>,
}

/// Why an investigation did not start or did not finish. Nothing is queued and nothing is
/// retried by itself: the user presses again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvestigationError {
    /// There is no such incident.
    UnknownIncident,
    /// The twin has not been started.
    NotStarted,
    /// The twin is paused.
    Paused,
    /// The incident's context watch is stale: no investigation starts from old readings.
    Stale {
        /// The context.
        context: ContextId,
        /// Since when.
        since: SystemTime,
    },
    /// A budget is used up.
    BudgetUsed {
        /// Which one.
        which: super::BudgetWhich,
    },
    /// No model is set up.
    NoModel,
    /// The app is locked.
    Locked,
    /// The model or its provider failed (Wave 7's typed errors are reused).
    Assistant(AssistantError),
}

/// Where an investigation is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvestigationState {
    /// Running; the steps are the reads made so far.
    Running {
        /// Tool calls made.
        tool_calls: u32,
        /// When the user pressed Investigate.
        started: SystemTime,
    },
    /// Finished with a diagnosis (stored on the incident).
    Done,
    /// Did not finish.
    Failed(InvestigationError),
    /// The user pressed Stop, or the twin was paused or the app locked. Nothing was written.
    Stopped,
}

/// The latest investigation of an incident, as the screens draw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Investigation {
    /// The incident.
    pub incident: IncidentId,
    /// Where it is.
    pub state: InvestigationState,
    /// The reads so far, in the engine's words.
    pub steps: Vec<ReadStep>,
    /// The host the reads and questions go to, named before the press.
    pub host: String,
}
