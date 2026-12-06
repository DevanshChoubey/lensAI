//! Delivery tools (Wave 10, tasks 10a to 10c): what the app reads and asks of Argo CD, Flux and
//! Argo Rollouts, as pure functions over [`crate::CustomObject`]. Rows and details are parsed
//! here, closed status values stay closed (an unknown string is `Unsupported`, never the nearest
//! value), and every action is a JSON merge patch built here and sent by `kubecortex-api` through the
//! gated patch. No cluster call and no clock live in this module (rules A1, A3, C5).

mod argo;
mod argo_actions;
mod argo_ops;
mod argo_secrets;
mod attention;
mod flux;
mod flux_actions;
mod flux_kinds;
mod found_health;
mod gitops;
mod gitops_modes;
mod gitops_sort;
mod gitops_view;
mod json;
mod kinds;
mod managed_reading;
mod owned;
mod patch;
mod reported;
mod resource_events;
mod rollout_actions;
mod rollouts;
mod story;
#[cfg(test)]
mod tests_w29;
#[cfg(test)]
mod tests_w30;
#[cfg(test)]
mod tests_w30_found;
#[cfg(test)]
mod tests_w30_owned;
#[cfg(test)]
mod tests_w30_rollouts;

pub use argo::{
    ArgoAppDetail, ArgoAppRow, ArgoAppSetRow, ArgoCondition, ArgoDeletion, ArgoDestination,
    ArgoHistoryEntry, ArgoProjectRow, ArgoResource, ArgoSource, AutoSync, HealthSource, Initiator,
    OperationPhase, OperationState, SyncSummary,
};
pub use argo_actions::{
    RefreshKind, SyncOptions, refresh_patch, sync_effect, sync_patch, sync_warnings,
};
pub use argo_ops::{
    SyncResource, auto_sync_patch, auto_sync_warnings, rollback_patch, sync_selected_patch,
    terminate_patch,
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
pub use found_health::{Found, FoundHealth, found_health, newest_job};
pub use gitops::{
    Cell as GitOpsCell, FluxState, GitOpsEvent, GitOpsItem, GitOpsKind, GitOpsTool, LastEvent,
    Lifecycle, PolicyKind, SourceLine, Urgency, gitops_items, recent_events, sort_by_name,
    sort_by_urgency,
};
pub use gitops_modes::{
    ProjectSummary, SourceSummary, facet_counts, in_view, project_summaries, source_summaries,
};
pub use gitops_sort::{GitOpsSort, sort_items};
pub use gitops_view::{
    Facet, FacetGroup, FacetPicks, GitOpsSummary, HealthSegment, SummaryTile, facets, health_word,
    needs_attention, passes, sync_word,
};
pub use kinds::KindPresence;
pub use managed_reading::{ManagedByEvidence, ManagedByReading, ObjectMarks, TrackingKnowledge};
pub use owned::{
    KindRead, OWNED_CAP, OWNED_DEPTH, OwnedKind, OwnedNode, OwnedObject, OwnedRefusal, OwnedTree,
    WORKLOAD_KINDS, is_workload_kind, owned_scope, owned_tree,
};
pub use patch::{DeliveryWarning, PatchSubresource, Refusal, WarningKind};
pub use reported::Reported;
pub use resource_events::{RESOURCE_EVENTS, ResourceEvents, resource_events};
pub use rollout_actions::{RolloutAction, rollout_patch};
pub use rollouts::{
    AnalysisPhase, AnalysisRef, AnalysisRole, AnalysisRunRow, AnalysisState, MetricResult,
    ReplicaCounts, RolloutDetail, RolloutRow, RolloutStep, RolloutStepKind, RolloutStrategy,
    StepProgress, StepState,
};
pub use story::{
    ArgoCard, AttentionLine, FluxCard, FoundBy, Issue, IssueLevel, OperationEntry, Outcome,
    RevisionChain, RolloutActivity, RolloutPick, RolloutsCard, app_activity, app_issues, argo_card,
    attention_lines, flux_card, revision_chain, rollout_activity, rollouts_card, source_failing,
};
