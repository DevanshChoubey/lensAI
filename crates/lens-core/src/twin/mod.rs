//! The SRE twin's data (Wave 8): findings from deterministic detectors, the incidents that group
//! them, the investigations a user starts, the proposals those end in, what the twin remembers,
//! and the state it is honest about.
//!
//! Every type is closed (rule A3) and serialisable. The engine makes all of it: a detector never
//! asks a model, a diagnosis cites reads the engine made, and a proposal is one of Wave 7's
//! `ProposalKind`s that still needs a human's confirmation (rules A1, A10, D6). Nothing here holds a
//! Secret value (rule D7). Step 0 of Wave 8 freezes these shapes; tasks A8 to H8 fill the engine.

mod activity;
mod budget;
mod coverage;
mod error;
mod finding;
mod incident;
mod input;
mod investigation;
mod landing;
mod memory;
mod policy;
mod status;
#[cfg(test)]
mod tests;

pub use activity::{
    ActivityEntry, ActivityFilter, ActivityKind, ApprovalRecord, BoundTo, Decision, Subject,
};
pub use budget::{Budget, BudgetScope, BudgetUse, BudgetWhich, Meter};
pub use coverage::{Coverage, NamespaceCoverage, NamespaceResult, NotCheckedReason};
pub use error::{NOT_BUILT, TwinError};
pub use finding::{
    DetectorKind, Finding, FindingFilter, FindingKey, FindingState, Reading, ReadingUnit,
    ReadingValue, TwinFindings, TwinSeverity,
};
pub use incident::{
    Diagnosis, Incident, IncidentId, IncidentProposal, IncidentState, NoAction, ProposalStatus,
    TimelineEntry, TimelineKind,
};
pub use input::{CertificateStatus, PodController, PodUsage, WorkloadConfig};
pub use investigation::{Investigation, InvestigationError, InvestigationState, InvestigationUse};
pub use landing::{GitOpsManager, Landing, LandingOutcome};
pub use memory::{
    Baseline, BaselineMeasure, Fact, FactHow, MemoryKey, MemorySnapshot, Runbook, Tombstone,
};
pub use policy::{
    BlockedSwitch, ContextPolicy, NamespacePolicy, NotifyTargets, PolicyChange, TwinPolicy,
};
pub use status::{
    GapWhy, OpenCount, RoutineCheck, RoutineState, ShiftSummary, TwinBadge, TwinCondition,
    TwinIssue, TwinRun, TwinView, WatchGap, WatchRow, WatchState,
};
