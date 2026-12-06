//! Delivery tools (Wave 10, tasks 10a to 10c): what the app reads and asks of Argo CD, Flux and
//! Argo Rollouts, as pure functions over [`crate::CustomObject`]. Rows and details are parsed
//! here, closed status values stay closed (an unknown string is `Unsupported`, never the nearest
//! value), and every action is a JSON merge patch built here and sent by `kubecortex-api` through the
//! gated patch. No cluster call and no clock live in this module (rules A1, A3, C5).

mod argo;
mod argo_actions;
mod argo_secrets;
mod attention;
mod flux;
mod flux_actions;
mod flux_kinds;
mod json;
mod kinds;
mod managed_reading;
mod patch;
mod reported;
mod rollout_actions;
mod rollouts;

pub use argo::{
    ArgoAppDetail, ArgoAppRow, ArgoAppSetRow, ArgoCondition, ArgoDestination, ArgoHistoryEntry,
    ArgoProjectRow, ArgoResource, ArgoSource, AutoSync, Initiator, OperationPhase, OperationState,
    SyncSummary,
};
pub use argo_actions::{
    RefreshKind, SyncOptions, refresh_patch, sync_effect, sync_patch, sync_warnings,
};
pub use argo_secrets::{
    ALLOWED_SECRET_KEYS, ARGO_SECRET_TYPE_LABEL, ArgoClusterRow, ArgoRepoRow, ArgoSecrets,
    RawArgoSecret, RepoKind, RepoType, UnsupportedSecret,
};
pub use attention::{Attention, AttentionReason, AttentionTracker};
pub use flux::{
    FluxCondition, FluxDetail, FluxRow, FluxSourceRef, FluxTarget, RECONCILE_ANNOTATION,
};
pub use flux_actions::{reconcile_patch, resume_patch, suspend_patch};
pub use flux_kinds::FluxResourceKind;
pub use kinds::KindPresence;
pub use managed_reading::{ManagedByEvidence, ManagedByReading, ObjectMarks, TrackingKnowledge};
pub use patch::{DeliveryWarning, PatchSubresource, Refusal, WarningKind};
pub use reported::Reported;
pub use rollout_actions::{RolloutAction, rollout_patch};
pub use rollouts::{
    AnalysisPhase, AnalysisRef, AnalysisRole, AnalysisRunRow, AnalysisState, MetricResult,
    ReplicaCounts, RolloutDetail, RolloutRow, RolloutStep, RolloutStepKind, RolloutStrategy,
    StepProgress, StepState,
};
