//! Scaling (Wave 11): HPA v2, VPA, KEDA, Karpenter, the scaling chain and replica history. Pure:
//! `kubecortex-api` reads the cluster and passes what it saw here (rules A1, C5).

mod actions;
mod chain;
mod common;
mod history;
mod home;
mod hpa;
mod inputs;
mod karpenter;
mod keda;
mod vpa;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_chain;
#[cfg(test)]
mod tests_parse;

pub use actions::{
    Overrider, ProtectKind, ScalingPatch, overriders, pause_scaled_object, pin_replicas, protect,
    resume_scaled_object,
};
pub use chain::{
    ChainItem, ChainNode, ChainStage, LinkEvidence, LinkState, NodePresence, ScalingChain,
    scaling_chain,
};
pub use common::{Amount, Milli, OwnerLink, ScalableKind, TargetRef, ToolRead, WorkloadRef};
pub use history::{GapReason, HISTORY_LABEL, HistoryEntry, ReplicaHistory, ReplicaRecorder};
pub use home::{
    AttentionItem, AttentionKind, AttentionLevel, CountLine, RowStatus, Scaler, ScalerKind,
    ScalingHome, ScalingRow, ScalingTool, ToolStatus, scaling_home,
};
pub use hpa::{
    HpaBehavior, HpaCondition, HpaConditionType, HpaCurrent, HpaDetail, HpaMetric, HpaMetricKind,
    HpaPolicy, HpaRules, HpaTarget, MetricIdentity, PolicyType, SelectPolicy,
};
pub use inputs::{
    KarpenterInputs, KedaInputs, NodeMark, PendingPod, PodEvent, ScalingInputs, WorkloadInfo,
};
pub use karpenter::{
    DO_NOT_DISRUPT, KarpCondition, NODEPOOL_LABEL, NodeClaim, NodeClaimStage, NodeClassRef,
    NodePool, PoolLimit, Protection, parse_node_claim, parse_node_pool,
};
pub use keda::{
    AuthKind, AuthRef, AuthSource, KEDA_PAUSED, KEDA_PAUSED_REPLICAS, KedaCondition, KedaPause,
    KedaTrigger, MetricHealth, MetricHealthStatus, ScaledObject, TriggerAuth, parse_scaled_object,
    parse_trigger_auth,
};
pub use vpa::{
    VpaCondition, VpaContainer, VpaContainerMode, VpaDetail, VpaRange, VpaUpdateMode, parse_vpa,
};
