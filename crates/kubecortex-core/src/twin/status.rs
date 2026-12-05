//! The twin's state, always honest: what the user chose, what is true, and the one badge that
//! `kubecortex-api` computes from both (rule C5). Gaps while the app was closed are unknown, not absent.

use super::{ActivityEntry, Budget, BudgetScope, BudgetUse, IncidentId, NotCheckedReason};
use crate::{AssistantStatus, ContextId, Freshness};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// What the user chose. Every launch starts at `NotStarted` (Wave 8 O2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwinRun {
    /// Nothing watched, detected or investigated yet.
    NotStarted,
    /// Watching the contexts marked as watched.
    Running,
    /// Paused by the user.
    Paused,
}

/// Something that is true of the twin, layered on `TwinRun`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwinCondition {
    /// A watched context's watch dropped; its findings are stale.
    ContextStale {
        /// The context.
        context: ContextId,
        /// Since when.
        since: SystemTime,
    },
    /// The last investigation the user pressed got no answer. Set only by that result: the twin
    /// never probes the provider.
    ModelUnreachable {
        /// When it failed.
        since: SystemTime,
    },
    /// No model is set up.
    NoModel,
    /// A budget is used up.
    BudgetUsed {
        /// Whose.
        scope: BudgetScope,
    },
    /// A context marked as watched cannot be watched.
    ContextNotWatchable {
        /// The context.
        context: ContextId,
        /// Why.
        why: NotCheckedReason,
    },
}

/// The one badge. Precedence: Paused, `NotStarted`, `ContextStale`, `ModelUnreachable`,
/// `BudgetUsed`, `NoModel`, Running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwinBadge {
    /// Paused by the user.
    Paused,
    /// Not started this session.
    NotStarted,
    /// A watched context is stale.
    ContextStale,
    /// The model did not answer the last press.
    ModelUnreachable,
    /// A budget is used up.
    BudgetUsed,
    /// No model is set up.
    NoModel,
    /// Running, with nothing wrong.
    Running,
}

impl TwinBadge {
    /// The words on the status strip.
    pub fn label(self) -> &'static str {
        match self {
            Self::Paused => "Paused",
            Self::NotStarted => "Not started",
            Self::ContextStale => "Context stale",
            Self::ModelUnreachable => "Model unreachable",
            Self::BudgetUsed => "Budget used up",
            Self::NoModel => "No model set up",
            Self::Running => "Running",
        }
    }

    /// Whether nothing is being watched, so nothing shown is current.
    pub fn is_idle(self) -> bool {
        match self {
            Self::Paused | Self::NotStarted => true,
            Self::ContextStale
            | Self::ModelUnreachable
            | Self::BudgetUsed
            | Self::NoModel
            | Self::Running => false,
        }
    }
}

/// The rail badge: open incidents, red when one is high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCount {
    /// Incidents that are not closed and not "no action needed".
    pub total: u32,
    /// How many of them are high severity.
    pub high: u32,
}

/// A watched context's state on Twin home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchState {
    /// Being watched, with the freshness of the input.
    Watching(Freshness),
    /// Marked as watched but the twin is not running.
    NotWatching,
    /// Marked as watched but cannot be, with the reason.
    Cannot(NotCheckedReason),
}

/// One row of "Watched contexts".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchRow {
    /// The context.
    pub context: ContextId,
    /// Its state.
    pub state: WatchState,
}

/// A period the twin did not watch. What happened then is unknown, not absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchGap {
    /// When it began (after a crash: the last heartbeat, so the real start may be earlier).
    pub from: SystemTime,
    /// When it ended; `None` while it lasts.
    pub until: Option<SystemTime>,
    /// Why.
    pub why: GapWhy,
}

/// Why a gap exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GapWhy {
    /// The user paused the twin.
    Paused,
    /// The app was closed.
    AppClosed,
    /// The app did not shut down cleanly; the gap starts at the last heartbeat, "at least".
    AppCrashed,
}

/// How a routine check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoutineState {
    /// Done, nothing to say.
    Done,
    /// Done, something needs attention.
    Attention,
    /// Done, a note.
    Note,
    /// Could not run, with the reason in the result text.
    CouldNotCheck,
}

/// One routine check (daily report, certificates, versions, risky config).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineCheck {
    /// Its name.
    pub name: String,
    /// When it runs ("08:00 daily").
    pub schedule: String,
    /// When it last ran; `None` is "never".
    pub last_ran: Option<SystemTime>,
    /// The engine's result text.
    pub result: String,
    /// How it stands.
    pub state: RoutineState,
    /// The incident it points at, if any.
    pub incident: Option<IncidentId>,
}

/// The shift summary, computed from stored incidents and the activity log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftSummary {
    /// When the app was opened this time.
    pub since: Option<SystemTime>,
    /// The gaps in watching, stated as unknown.
    pub gaps: Vec<WatchGap>,
    /// Incidents opened since.
    pub opened: u32,
    /// Of those, closed with no action needed.
    pub closed_no_action: u32,
    /// Changes the user approved, in the engine's words.
    pub approved: Vec<String>,
    /// Incidents that need the user.
    pub needs_you: Vec<IncidentId>,
}

/// A file of the twin's store that could not be used; it is not overwritten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwinIssue {
    /// The file name.
    pub file: String,
    /// What is wrong with it.
    pub reason: String,
}

/// Everything Twin home and the chrome draw, worked out by the engine (rule C5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwinView {
    /// What the user chose.
    pub run: TwinRun,
    /// The one badge.
    pub badge: TwinBadge,
    /// Every active condition, for the banner.
    pub conditions: Vec<TwinCondition>,
    /// When the detectors last ran.
    pub last_ran: Option<SystemTime>,
    /// Whether what is shown is from a run in progress (false: "nothing below is current").
    pub current: bool,
    /// The rail badge.
    pub open: OpenCount,
    /// The incidents an investigation is running for.
    pub investigating: Vec<IncidentId>,
    /// Incidents no one has pressed Investigate on.
    pub not_investigated: u32,
    /// The marked contexts.
    pub watching: Vec<WatchRow>,
    /// The assistant's model status (the twin uses its provider, Wave 8 O12).
    pub model: AssistantStatus,
    /// The budget the meters show, for the active context.
    pub budget: Budget,
    /// Meters, per limit.
    pub meters: Vec<BudgetUse>,
    /// The shift summary.
    pub shift: ShiftSummary,
    /// The routine checks.
    pub routine: Vec<RoutineCheck>,
    /// Files that could not be used.
    pub issues: Vec<TwinIssue>,
    /// The latest few activity lines, newest first (the full log is `Api::twin_activity`).
    pub recent: Vec<ActivityEntry>,
}
