//! Shared domain types for KubeCortex AI (rules A1, A2, A4, C6). Every type is serialisable, so the
//! same results can later cross a process boundary (a web or in-cluster mode).
//!
//! Headless: this crate never depends on a UI crate (rule C1) or on kubecortex (rule C2).

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

mod action;
mod admission;
mod age;
mod apply;
mod assistant;
mod cells;
mod certs;
mod checks;
pub mod compare;
mod context;
mod context_display;
mod custom;
mod delivery;
mod deployments;
mod ellipsis;
pub mod esync;
mod events;
mod forward;
mod gateway;
mod helm;
mod helm_history;
mod helm_hooks;
mod insights;
mod json_log;
mod kind_detail;
mod kinds;
mod known;
mod lock;
mod logs;
mod mcp;
mod metrics;
mod nodes;
mod object;
mod object_details;
mod object_op;
mod operators;
mod overview;
mod path;
mod pod_detail;
mod problems;
mod quantity;
mod query;
mod rail_labels;
mod rbac;
mod rows;
mod scaling;
mod scope;
mod secrets;
mod settings;
pub mod sre;
mod terminal;
mod topology;
mod traffic;
mod upgrade;
mod vt;
mod workload_action;
mod workload_words;

pub use action::{Action, ActionOutcome, DryRun, PodOwner};
pub use admission::{
    ADMISSION_GROUP, AdmissionBody, AdmissionDetail, AdmissionFacts, AdmissionKind,
    AdmissionKindState, AdmissionRow, AdmissionRule, ClientTarget, FailurePolicy, MatchPolicy,
    MatchView, MutationView, NamedExpression, Operation, ParamKind, ParamNotFound, ParamRefView,
    PatchType, ReinvocationPolicy, RuleScope, SelectorOp, SelectorRequirement, SelectorView,
    SideEffects, ValidationAction, ValidationView, WebhookView,
};
pub use age::{age_since, human_age};
pub use apply::{
    ApplyCheck, ApplyConflict, ApplyOutcome, Compared, DiffKind, DiffLine, FieldChange, OwnerKind,
};
pub use assistant::{
    Answer, AnswerBlock, AssistantError, AssistantStatus, ConversationId, KeyState, KeychainState,
    ModelEntry, Origin, PROVIDER_MESSAGE_CAP, Proposal, ProposalId, ProposalKind, ProposedAction,
    ProviderLabel, ReadState, ReadStep, SetupStep, Source, SourceId, SourceKind, SourceTarget,
};
pub use cells::{Cell, CellKey, KindRow, Tone};
pub use certs::{
    CertError, CertRow, CertStatus, Certificate, CertificateReport, EcCurve, Expiry, IngressUse,
    IngressUses, KeyKind, San, TlsSecretCrt, TlsSecrets, UsedBy, certificate_report, parse_pem,
};
pub use checks::{
    BudgetSelector, CheckFinding, CheckGroup, CheckId, CheckInputs, CheckReport, CheckRow,
    CheckSkips, CheckStatus, CheckedKind, ContainerFacts, LabelSelector, Requirement,
    WorkloadChecks, WorkloadFacts, WorkloadId, run_checks,
};
pub use context::{ContextId, ContextInfo};
pub use context_display::{COLOR_SLOTS, ContextDisplay, assign_color_slots, initials};
pub use custom::{Access, ApiGroupKinds, CrdKind, CustomList};
pub use delivery::*;
pub use deployments::{DeploymentCondition, DeploymentRow, DeploymentStrategy, RolloutState};
pub use ellipsis::{ELLIPSIS, middle_ellipsis};
pub use events::{EventReasonCount, EventRow, EventType, reason_counts};
pub use forward::{ForwardId, ForwardRequest, ForwardState, ForwardSummary};
pub use gateway::{
    AllowedFrom, AncestorView, BackendView, CondState, GATEWAY_GROUP, GatewayBody, GatewayDetail,
    GatewayFacts, GatewayKind, GatewayKindState, GatewayRow, GrantFrom, GrantTo, GwCondition,
    GwRef, Health, ListenerView, ParentView, ReferenceStatus, RuleView, ServiceRoute, TlsMode,
    health_of, route_health, service_routes, worst_health,
};
pub use helm::{
    ChangeBody, ChangeKind, HelmBlock, HelmButton, HelmConflict, HelmInfo, HelmOp, HelmOutcome,
    ManifestLine, ManifestLineKind, ObjectChange, ObjectKey, PlanChanges, ReleaseDetail,
    ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow, ReleaseStatus, RevisionEntry,
    UnreadableRelease, release_secret_name,
};
pub use helm_history::UnreadableRevisions;
pub use helm_hooks::{HookPhase, ReleaseHook, ReleaseHooks};
pub use insights::{
    Cents, CostAmounts, CostGroup, CostParseError, CostReply, CostRow, CostRowValue,
    CostSourceStatus, CostTotals, CostUsage, CostWindow, ImageRef, NumberError, OpenCostService,
    ProxyAccess, ReportDetail, ReportKey, ReportSummary, RunningContainer, STALE_AFTER, VulnCounts,
    VulnFinding, VulnImageRow, VulnOverview, VulnRead, VulnSeverity, WireError, WorkloadName,
    age_words as vuln_age_words, cores_text, gib_text, parse_allocations, parse_report,
    parse_summaries, scaled_from_json, used_percent, vulnerability_overview,
};
pub use json_log::{JsonLog, pretty_json, read_json_log};
pub use kind_detail::{DetailSection, KindDetail, ObjectLink, SectionBody};
pub use kinds::KindList;
pub use known::{KindServed, Known, pick_version};
pub use lock::{LockState, LockWhy, SignInAttempt};
pub use logs::{
    LineFrom, LogLine, LogNotice, StreamState, is_kubelet_restart_line, sanitize_log_text,
};
pub use mcp::{
    AiCliTool, DeliveryTarget, McpActivity, McpCallResult, McpChange, McpClientId, McpClientRow,
    McpIndicator, McpOutcome, McpProposal, McpProposalState, PRODUCTION_IS_PR_ONLY,
    PullRequestDraft,
};
pub use metrics::{
    AwsCredentials, ClaimPhase, Exporter, ExporterCheck, ExternalAuth, ExternalFailure,
    ExternalPrometheus, ExternalTest, ForwardedPod, MAX_POINTS, MAX_SERIES, MIN_STEP_SECONDS,
    MetricGap, MetricPoint, MetricQuery, MetricRange, MetricScope, MetricSeries, MetricSource,
    MetricTarget, MetricUnit, MetricsSource, MetricsSourceStatus, MetricsSourceView,
    MetricsTransport, NodeNow, PodNow, PodOwnerKind, PortForwardAccess, PrometheusCandidate,
    PrometheusEndpoint, PrometheusFlavour, PvcFacts, ReplacedPod, STEP_LADDER, ShownUnit,
    UnreachableCause, WorkloadNow, WorkloadOwners, WorkloadPod, WorkloadResolution,
};
pub use nodes::{
    NodeCondition, NodePressure, NodeReady, NodeRow, NodeTaint, TaintEffect, pods_per_node,
};
pub use object::{ObjectRef, ResourceKind};
pub use object_details::{
    ContainerSpec, CustomRef, DetailsFact, DetailsPart, DetailsPod, DetailsPods, DetailsSection,
    DetailsTarget, DetailsValue, ObjectDetails, ResourceShare, ShareUnit, pod_status_is_failing,
    pod_tone,
};
pub use object_op::{ObjectFacts, ObjectOp, OpWords, known_kind, op_words};
pub use operators::{
    ARGO_DEFAULT_INSTANCE_LABEL, ArgoHealth, ArgoSync, ArgoTracking, CrdSeen, CustomObject,
    FluxKind, FluxReady, GatedPatchTarget, KindProbe, ManagedBy, ObjectLifecycle, OperatorFamily,
    OperatorPresence, OperatorStatus, OwnerMark, RolloutPhase, UnknownStatus, managed_by,
};
pub use overview::{
    Capacity, Count, CountState, ExcludedNode, KindCount, NodeUsage, NodeUsageCells, Overview,
};
pub use path::{
    HopState, LiveCheck, LiveOutcome, LiveRefusal, LiveReport, LiveRow, LiveState, LiveVia,
    PathCall, PathHop, PathReport, PathSource, PathVerdict,
};
pub use pod_detail::{
    ConditionStatus, ContainerDetail, ContainerState, OwnerRef, PodCondition, PodDetail,
};
pub use problems::{
    Evidence, PENDING_GRACE, Problem, ProblemInputs, ProblemKind, Severity, find_problems,
};
pub use quantity::{
    InvalidQuantity, NonFinite, QuantityError, SampleError, SampleValue, parse_bytes,
    parse_cpu_millis, parse_sample_scaled,
};
pub use query::{
    NamespacePart, PartState, QueryError, QueryErrorKind, QueryResult, ResultScope, Snapshot,
    Target,
};
pub use rail_labels::{RailLabel, assign_rail_labels};
pub use rbac::{
    AggregatedFrom, BindingKind, Effective, Flag, FlagKind, FlagScope, GrantScope, Identity,
    MergedRule, NonResourceRule, PolicyRule, RbacBinding, RbacKind, RbacObjects, ResourceRule,
    RoleDef, RoleKind, RoleRef, RulesReview, ServiceAccountRef, Subject, SubjectKind, Unresolved,
    UnresolvedWhy, UrlRule, aggregated_from, effective, find_role, flags, merge_review, role_rules,
};
pub use rows::{NamespacePhase, NamespaceRow, PodPhase, PodRow, ReadyCount};
pub use scaling::*;
pub use scope::{NamespaceScope, NamespaceSet, ReadScope, ScopeError};
pub use secrets::{SecretKey, SecretRow, SecretValue, zero_in_place};
pub use settings::{
    AppliedSettings, AssistantSettings, Density, GitHostLink, LockAfter, LogsToModel,
    PODS_COLUMN_WIDTHS, ProviderKind, ReduceMotion, RevealMode, SettingValue, Settings,
    SettingsIssue, SreTriageSettings, TextSize, Theme, TriagePreset, UpdateCheck, WatchReconnect,
    WatchReconnectEffect, WindowButtons,
};
pub use sre::{
    CertificateStatus, DetectorKind, Finding, FindingFilter, FindingKey, FindingState,
    PodController, PodUsage, Reading, ReadingUnit, ReadingValue, TwinFindings, WorkloadConfig,
};
pub use terminal::{NoShell, NodeShellPod, TermSize, TermState, TerminalKind};
pub use topology::{
    CapNotice, CardLines, EdgeSource, EdgeStyle, EndpointsInput, EnvHostRef, HiddenCount,
    IngressBackend, IngressInput, IngressRule, MissingKind, MissingNode, NodeId, NodeKind, Placed,
    PortRef, Readiness, ServiceInput, TOPOLOGY_NODE_CAP, TopologyEdge, TopologyGraph,
    TopologyInputs, TopologyLayout, TopologyNode, TopologyOutcome, TopologySummary, TopologyView,
    WorkloadInput, WorkloadKind,
};
pub use traffic::{
    OddFigure, OddPod, TileState, TrafficPod, TrafficReport, TrafficTile, odd_pod_out,
};
pub use upgrade::{
    AggregatedRow, BudgetRow, ControlPlane, GUIDE_COVERS_THROUGH, GUIDE_SOURCE, KubeVersion,
    ManifestObject, NodeKubelet, REMOVALS, ReleaseObjects, Removal, RemovedApis, RemovedUse,
    SkewRow, SkewVerdict, UpgradeInputs, UpgradePart, UpgradeReport, VersionError, check_upgrade,
};
pub use vt::{DEFAULT_SCROLLBACK_LINES, TermAttrs, TermCell, TermColor, TermCursor, TermGrid};
pub use workload_action::{
    INSTANTIATE_ANNOTATION, ImageChange, JobNameError, JobShapeError, MAX_JOB_NAME, WorkloadAction,
    job_from_cronjob, manual_job_name,
};
pub use workload_words::{
    ActionFacts, ContainerImage, ImageRow, WorkloadView, WorkloadWords, workload_words,
};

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
    /// The less fresh of two values (rule A2), for a result worked out from both: stale beats
    /// snapshot beats live. Two stale values keep the earlier drop time, two snapshots the
    /// earlier time, so the answer never looks newer than its oldest input.
    #[must_use]
    pub fn least_fresh(self, other: Self) -> Self {
        match (self, other) {
            (Self::Stale { since: a }, Self::Stale { since: b }) => Self::Stale { since: a.min(b) },
            (stale @ Self::Stale { .. }, Self::Live | Self::Snapshot { .. })
            | (Self::Live | Self::Snapshot { .. }, stale @ Self::Stale { .. }) => stale,
            (Self::Snapshot { at: a }, Self::Snapshot { at: b }) => Self::Snapshot { at: a.min(b) },
            (snap @ Self::Snapshot { .. }, Self::Live)
            | (Self::Live, snap @ Self::Snapshot { .. }) => snap,
            (Self::Live, Self::Live) => Self::Live,
        }
    }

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
    fn the_less_fresh_input_wins() {
        // provenance: derived from rule A2: a result is no fresher than its oldest input.
        // Ranks: Live < Snapshot < Stale; equal ranks keep the earlier time.
        let t1 = UNIX_EPOCH + Duration::from_hours(500_000);
        let t2 = t1 + Duration::from_mins(1);
        let (live, snap1, snap2) = (
            Freshness::Live,
            Freshness::Snapshot { at: t1 },
            Freshness::Snapshot { at: t2 },
        );
        let (stale1, stale2) = (
            Freshness::Stale { since: t1 },
            Freshness::Stale { since: t2 },
        );
        assert_eq!(live.least_fresh(live), live);
        assert_eq!(live.least_fresh(snap2), snap2);
        assert_eq!(snap2.least_fresh(live), snap2);
        assert_eq!(snap2.least_fresh(snap1), snap1);
        assert_eq!(snap1.least_fresh(stale2), stale2);
        assert_eq!(stale2.least_fresh(live), stale2);
        assert_eq!(stale2.least_fresh(stale1), stale1);
        assert_eq!(stale1.least_fresh(stale2), stale1);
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
