//! Budgets: what one context may spend on investigations. Counted in calls, minutes and tokens,
//! never dollars (no price is guessed, Wave 8 O11).

use crate::ContextId;
use serde::{Deserialize, Serialize};

/// The limits of one context. All at least 1 (the policy refuses less); `tokens_per_day` is
/// optional because a provider may not report usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    /// Investigations per hour.
    pub investigations_per_hour: u32,
    /// Investigations per day.
    pub investigations_per_day: u32,
    /// Model tokens per day, in units; `None` means no token limit is set.
    pub tokens_per_day: Option<u64>,
    /// Tool calls per investigation.
    pub tool_calls: u32,
    /// Minutes per investigation.
    pub minutes: u32,
}

impl Default for Budget {
    /// The plan's defaults: 20 tool calls and 6 minutes per investigation (Wave 8 plan,
    /// "Budgets"); the per-hour and per-day counts are the mock's.
    fn default() -> Self {
        Self {
            investigations_per_hour: 6,
            investigations_per_day: 20,
            tokens_per_day: None,
            tool_calls: 20,
            minutes: 6,
        }
    }
}

/// Which limit is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BudgetWhich {
    /// Investigations per hour.
    PerHour,
    /// Investigations per day.
    PerDay,
    /// Tokens per day.
    Tokens,
    /// Tool calls in one investigation.
    ToolCalls,
    /// Minutes in one investigation.
    Minutes,
}

impl BudgetWhich {
    /// The limit in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::PerHour => "investigations this hour",
            Self::PerDay => "investigations today",
            Self::Tokens => "model tokens today",
            Self::ToolCalls => "tool calls",
            Self::Minutes => "minutes",
        }
    }
}

/// Whose budget is used up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetScope {
    /// One context's (budgets are per context).
    Context(ContextId),
}

/// One meter on Twin home: use against limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Meter {
    /// A count against a limit.
    Count {
        /// Used so far.
        used: u64,
        /// The limit.
        limit: u64,
    },
    /// The provider does not report this, so the number is not shown (rule A1).
    NotReported,
}

/// What one context has used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetUse {
    /// The context.
    pub context: ContextId,
    /// The limit meant.
    pub which: BudgetWhich,
    /// Its meter.
    pub meter: Meter,
}
