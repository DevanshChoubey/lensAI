//! What the twin remembers: baselines the engine computes, facts and runbooks with a source.
//! Never a secret value (rule D7): text the user types or imports passes the masking list and a
//! hit is refused, not stored.

use super::IncidentId;
use crate::ContextId;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// What a baseline measures. Closed; a measure that needs an unbuilt input (pod metrics, IR-2) is
/// not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BaselineMeasure {
    /// Container restarts per day.
    RestartsPerDay,
    /// Warning events per hour.
    WarningEventsPerHour,
}

impl BaselineMeasure {
    /// The measure in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::RestartsPerDay => "restarts a day",
            Self::WarningEventsPerHour => "warning events an hour",
        }
    }

    /// The word used in a memory key ("restarts").
    pub fn code(self) -> &'static str {
        match self {
            Self::RestartsPerDay => "restarts",
            Self::WarningEventsPerHour => "warning-events",
        }
    }
}

/// A baseline: what is normal for one workload. Computed by the engine from daily minimum and
/// maximum readings, never by a model, and no raw sample is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    /// The context.
    pub context: ContextId,
    /// The namespace.
    pub namespace: Option<String>,
    /// The workload's name.
    pub workload: String,
    /// What is measured.
    pub measure: BaselineMeasure,
    /// The low end of normal.
    pub low: i64,
    /// The high end of normal.
    pub high: i64,
    /// The window the figures cover, in days.
    pub window_days: u32,
    /// How many of those days the app was actually open and read it.
    pub days_covered: u32,
    /// When the engine last updated it.
    pub updated: SystemTime,
    /// The user edited it; the engine stops updating it until it is reset.
    pub edited_by_you: bool,
}

impl Baseline {
    /// The key Forget leaves as a tombstone (`baseline:checkout-api:restarts`).
    pub fn key(&self) -> MemoryKey {
        MemoryKey::Baseline(format!(
            "baseline:{}:{}",
            self.workload,
            self.measure.code()
        ))
    }
}

/// How a fact got into memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FactHow {
    /// An incident's outcome the user confirmed with Remember outcome.
    Confirmed,
    /// Typed by the user in Memory.
    YouToldIt,
    /// Taken from an imported runbook.
    FromRunbook,
    /// Learned by the engine from a verified fix.
    Learned,
}

impl FactHow {
    /// The word on the fact's row.
    pub fn label(self) -> &'static str {
        match self {
            Self::Confirmed => "Confirmed",
            Self::YouToldIt => "You told it",
            Self::FromRunbook => "From a runbook",
            Self::Learned => "Learned",
        }
    }
}

/// A fact. It exists only with a source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// A per-store counter.
    pub id: u64,
    /// The context.
    pub context: ContextId,
    /// The fact.
    pub text: String,
    /// Where it comes from: an incident code, "you" or a runbook.
    pub source: String,
    /// How it got here.
    pub how: FactHow,
    /// When it was added.
    pub added: SystemTime,
}

/// A runbook the user imported (a file or pasted text; the twin never fetches a URL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runbook {
    /// A per-store counter.
    pub id: u64,
    /// The context.
    pub context: ContextId,
    /// The title.
    pub title: String,
    /// A label for where it came from ("Team runbook").
    pub source_label: String,
    /// The text, up to 64 KiB. It is sent to the model when an investigation uses it.
    pub text: String,
    /// The text has a line starting "Ask first": a proposal for what it covers waits for a
    /// person (the mock's INC-0413). Set by the engine when it reads the text, not by a model.
    pub ask_first: bool,
    /// When it was read in.
    pub read_at: SystemTime,
    /// The incidents that used it.
    pub used_by: Vec<IncidentId>,
}

/// Which item an edit or Forget is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MemoryKey {
    /// A baseline, by its key text.
    Baseline(String),
    /// A fact, by id.
    Fact(u64),
    /// A runbook, by id.
    Runbook(u64),
}

/// What Forget leaves: the reading's key only, never the text, so it is not learned again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    /// The key, for example `baseline:checkout-api:restarts`.
    pub key: String,
    /// When it was forgotten.
    pub at: SystemTime,
}

/// The twin's memory, as Memory draws it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    /// Baselines, sorted by context, workload and measure.
    pub baselines: Vec<Baseline>,
    /// Facts, oldest first.
    pub facts: Vec<Fact>,
    /// Runbooks, oldest first.
    pub runbooks: Vec<Runbook>,
    /// Forgotten readings.
    pub tombstones: Vec<Tombstone>,
}
