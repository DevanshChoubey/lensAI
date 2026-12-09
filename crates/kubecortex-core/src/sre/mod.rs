//! The SRE agent's finding types: what a deterministic detector saw, how serious it is, and the
//! readings behind it (rules A1, A2, C5, A8). Moved here from the removed SRE twin in Wave 31 so
//! the detectors of the SRE agent can reuse them. Every type is closed (rule A3) and
//! serialisable, and nothing here holds a Secret value (rule D7).

mod finding;
mod input;
mod issue;
#[cfg(test)]
mod tests;
mod triage;

pub use finding::{
    DetectorKind, Finding, FindingFilter, FindingKey, FindingState, Reading, ReadingUnit,
    ReadingValue, Severity, TwinFindings,
};
pub use input::{
    ApiServiceState, BudgetState, CertificateStatus, ChangeEvent, ChangeSource, DeletingObject,
    EventRate, Input, OomSighting, OperatorCondition, OperatorKind, PodController, PodUsage,
    Presence, ReferenceCheck, ReferenceKind, RestartBaseline, ServiceLoadBalancer, SupportEntry,
    VolumePhase, VolumeState, WorkloadConfig,
};
pub use issue::{
    ChannelPush, GroupKind, Issue, IssueId, IssueState, MuteRule, MuteScope, PickedUp, SentMark,
    SnoozeFor, WhatChanged,
};
pub use triage::{ExplainAnswer, Triage, TriageBasis, TriageNeed, TriageResult, TriageVerdict};
