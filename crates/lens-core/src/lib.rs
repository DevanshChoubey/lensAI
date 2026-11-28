//! Shared domain types for lens-oss (rules A1, A2, A4, C6). Every type is serialisable, so the
//! same results can later cross a process boundary (a web or in-cluster mode).
//!
//! Headless: this crate never depends on a UI crate (rule C1) or on srelens (rule C2).

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

mod action;
mod age;
mod context;
mod events;
mod logs;
mod object;
mod pod_detail;
mod query;
mod rows;

pub use action::{Action, ActionOutcome, DryRun};
pub use age::{age_since, human_age};
pub use context::{ContextId, ContextInfo, NamespaceScope};
pub use events::{EventRow, EventType};
pub use logs::{LogLine, StreamState, sanitize_log_text};
pub use object::{ObjectRef, ResourceKind};
pub use pod_detail::{
    ConditionStatus, ContainerDetail, ContainerState, OwnerRef, PodCondition, PodDetail,
};
pub use query::{QueryError, QueryErrorKind, QueryResult, ResultScope, Snapshot, Target};
pub use rows::{NamespacePhase, NamespaceRow, PodPhase, PodRow, ReadyCount};

/// How current a piece of cluster state is (rule A2). Part of every query result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Freshness {
    /// A watch is connected and delivering changes.
    Live,
    /// The watch dropped at `since`; what is shown is the last state seen before that.
    Stale {
        /// When the watch dropped.
        since: SystemTime,
    },
    /// One list call, taken at `at`, with no watch behind it.
    Snapshot {
        /// When the list was taken.
        at: SystemTime,
    },
}

impl Freshness {
    /// Whether the state may be shown as current. Only a connected watch qualifies.
    pub fn is_live(self) -> bool {
        match self {
            Self::Live => true,
            Self::Stale { .. } | Self::Snapshot { .. } => false,
        }
    }
}

/// What an action can do to a cluster (rule A4). Decides whether it needs confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ActionRisk {
    /// Reads only.
    Read,
    /// Changes the cluster in a way that can be undone by another write (label, annotate, scale up).
    Write,
    /// Deletes, drains, scales to zero, rolls back, uninstalls, reveals a secret or opens a node
    /// shell. Always confirmed, naming context, namespace, kind, name and effect.
    Destructive,
}

impl ActionRisk {
    /// Whether the action must pass the confirmation gate before it runs.
    pub fn needs_confirmation(self) -> bool {
        match self {
            Self::Read | Self::Write => false,
            Self::Destructive => true,
        }
    }
}

/// The source of the current time, passed in so code and tests never read the wall clock
/// directly (rules C6, E4).
pub trait Clock: Send + Sync {
    /// The current time.
    fn now(&self) -> SystemTime;
}

/// The real clock, for binaries.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn only_a_live_watch_counts_as_current() {
        // provenance: derived from rule A2 (docs/engineering-rules.md): stale and snapshot
        // state must never be shown as live.
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        assert!(Freshness::Live.is_live());
        assert!(!Freshness::Stale { since: t }.is_live());
        assert!(!Freshness::Snapshot { at: t }.is_live());
    }

    #[test]
    fn only_destructive_actions_need_confirmation() {
        // provenance: derived from rule A4 (docs/engineering-rules.md).
        assert!(!ActionRisk::Read.needs_confirmation());
        assert!(!ActionRisk::Write.needs_confirmation());
        assert!(ActionRisk::Destructive.needs_confirmation());
    }

    #[test]
    fn risks_order_from_read_to_destructive() {
        // provenance: derived from rule A4: a combined action takes the highest risk of its parts.
        assert!(ActionRisk::Read < ActionRisk::Write);
        assert!(ActionRisk::Write < ActionRisk::Destructive);
    }
}
