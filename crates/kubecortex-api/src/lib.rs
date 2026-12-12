//! The one facade the app, the CLI and the MCP server use to reach clusters (rules C2, C5).
//!
//! It is the only crate that imports the backend crates (`kubecortex_kube`, `kubecortex_registry` and the
//! others). It exposes the backend's capability catalog with each capability's risk, and [`Api`]:
//! requests that return a [`Ticket`] and watches that return a [`Watch`], both polled each frame
//! (rules D1 to D4), over a [`ClusterBackend`].

use kubecortex_core::ActionRisk;

#[macro_use]
mod scaling_methods;
#[macro_use]
mod esync;
mod actions;
mod ai_cli;
mod api;
pub mod applog;
mod apply;
pub mod changes_log;
mod external;
pub mod history_store;
pub mod timeline;
#[macro_use]
mod backend_delivery;
mod backend;
#[doc(hidden)]
mod delegate;
#[cfg(feature = "fixtures")]
mod fixture_backend;
mod forward;
mod helm;
mod kube_backend;
mod kubeconfig;
mod live;
mod lock;
mod logs;
mod mcp;
mod merge_patch;
mod metrics;
mod node_shell;
#[macro_use]
mod ops;
pub mod path;
mod pods_usage;
mod production;
mod reads;
mod reveal;
mod settings;
pub mod sre;
mod terminal;
#[cfg(all(test, unix))]
mod test_program;
mod toolbox;
mod topology;
mod web;
mod workload;
mod workload_logs;

pub use actions::{ActionPlan, Confirmation};
pub use ai_cli::{
    AI_CLI_NOT_ON_PRODUCTION, AiCliError, AiCliLaunch, PrivateFile, StarterInput, find_on_path,
    mcp_client_config, plan_launch, scoped_kubeconfig_text, starter_prompt,
};
pub use api::{
    ATTENTION_AFTER, AccessView, AiCliDetection, AiCliFiles, AiCliFound, AiCliMcp, AiCliOpened,
    AiCliRequest, Api, ApiError, CertificateReads, CompareAnswer, CompareError, CostSourceView,
    CoverageGap, DeliveryPlan, DeliveryPrepareError, ExternalSaveError, Fetched, KindSource,
    LiveTarget, MAX_IN_FLIGHT, MappedWatch, McpPlan, McpPlanKind, McpReview, McpRevoked,
    McpToolInfo, NO_POD_FS, NO_VOLUME_STATS, NODE_CHARTS, ObjectBody, ObjectHistory,
    OverviewSources, POD_CHARTS, POD_IO_CHARTS, PVC_CHARTS, PodHistory, PodsNotReady, ProblemReads,
    ProblemSources, ProposalReview, ReviewView, SreAgentStatus, SreCoverage, SreMuteError, SreRun,
    TAB_QUERIES, TRAFFIC_TILES, Ticket, TicketPoll, UPDATE_INTERVAL_SECS, UpgradeReads,
    WORKLOAD_CHARTS, Watch, event_warnings, needs_attention, no_pod_owner_reason, nodes_not_ready,
    pods_not_ready, update_due,
};
pub use apply::{ApplyPlan, ReplaceOutcome, ReplacePreview};
pub use backend::{BackendError, BoxFuture, ClusterBackend, ForwardPod, Repaint, WatchSink};
pub use esync::EsyncCreatePlan;
pub use external::{ExternalSecret, OfflineGate};
#[cfg(feature = "fixtures")]
pub use fixture_backend::{
    ActionBehavior, AppliedPatch, ApplyBehavior, CostScenario, CreatedExternalSecret, CreatedLog,
    DeliveryScenario, EsyncScenario, ExecScript, FIXTURE_RESOURCE_VERSION, FileScript,
    FixtureBackend, FixtureSeries, Gate, HelmAvailability, HelmRun, HelmScenario, LogStep,
    MOCK_FORWARDED_POD, MOCK_HELM_WEBHOOK_ERROR, MOCK_UNREADABLE_REASON, NamespaceFault,
    NetScenario, OpScenario, PromAnswer, PromScenario, Received, RevealBehavior, ScalingScenario,
    Scenario, Step, StoredRelease, StoredRevision, VulnScenario, crd_kind, demo_delivery,
    fixture_epoch, mock_kube_prom, mock_prom_candidates, mock_scaling_inputs,
    topology_fixtures_pub as topology_fixtures,
};
pub use forward::{DEFAULT_FORWARD_RECHECK, Forward, MAX_FORWARD_CONNECTIONS};
pub use helm::{HelmPlan, RevealedValues, ValuesPlan};
pub use kube_backend::KubeBackend;
pub use kubeconfig::kubeconfig_paths;
pub use kubecortex_capability::audit::AuditSink;
#[cfg(feature = "fixtures")]
pub use live::ScriptedProbe;
pub use live::{LiveProbe, NetProbe, ProxyAnswer, proxy_outcome, status_words};
pub use lock::{Authenticator, SignInOutcome, SignInProof, UnavailableAuthenticator};
#[cfg(feature = "fixtures")]
pub use lock::{FixtureAuthenticator, FixtureSignIn};
pub use logs::{DEFAULT_LOG_CAPACITY, LogRead, LogRequest, LogSink, LogStream};
pub use mcp::bridge as mcp_bridge;
pub use mcp::transport::{
    Platform as McpPlatform, Transport as McpTransport, TransportUnsupported,
};
pub use mcp::{MCP_NAME_MAX, McpError, McpToken, TokenError, check_mcp_client_name};
pub use merge_patch::{CONTROLLER_NOTE, MergePatchPlan, MergePatchRequest};
pub use metrics::{
    ChartHeader, ChartLine, ChartModel, FailureVerdict, GapKind, GapSpan, Hover, HoverRow,
    LineLabel, MetricAnswer, PairSide, ProbeVerdict, QueryRefusal, RangeReply, RequiredSeries,
    SourceCheck, StartReason, Started, build_chart, build_object_chart, build_pair_chart,
    build_workload_chart, check_failure, classify_failure, convert_range,
    convert_range_with_dropped, present_counts, present_names, probe_promql,
    probe_unlabelled_promql, probe_verdict, probe_verdict_counted, promql, promql_by_pod,
    query_failure, rate_window_seconds, required_series, second_probe, wants_port_forward_review,
};
pub use node_shell::{
    DEFAULT_NODE_SHELL_IMAGE, MANAGED_BY_LABEL, MANAGED_BY_VALUE, NODE_SHELL_LABEL,
    NODE_SHELL_NAMESPACE, NodeShellPlan, NodeShellSpec,
};
pub use ops::{
    Clash, ClashAnswer, CopyEnd, CopyRequest, CopyView, DEFAULT_DEBUG_IMAGE, DebugRequest,
    DebugStart, ExecEnd, ExecPipe, OpPlan, OpPreview, PodContainer, PodNow, Skipped, Transfer,
    UploadRequest, size_words,
};
pub use production::{
    ChangeKind, DeliverySource, GitSource, LinkedRepo, LinkedRepoError, PathRule, ProductionClass,
    ProductionDraft, ProductionFlagError, ProductionVerdict, SourceCandidate, change_of_proposal,
    find_source,
};
pub use reads::{KeyNames, LogView, ReadArgs, ReadLog, ReadResult, ReadTool, render};
pub use reveal::{REVEAL_LIFETIME, RevealCheck, RevealPermission, RevealPlan, Revealed};
pub use settings::{
    APP_ID_DIR_NAME, CONFIG_DIR_NAME, DirMigration, DirOutcome, LEGACY_CONFIG_DIR_NAME,
    SettingsError, SettingsStore, migrate_dir, migrate_renamed_dirs, open_audit_log, settings_path,
};
pub use terminal::{
    DEFAULT_TERMINAL_BUFFER, ExecCommand, ExecError, ExecRequest, LocalEnv, LocalTerminalConfig,
    MAX_OUTPUT_CHUNK, MAX_WRITE, NodeShellCleanup, SHELLS, TermInput, TermIo, TermOutput, TermSink,
    TermWriteError, TerminalSession,
};
/// The connection a backend carries to a pod for a port forward.
pub use tokio::net::TcpStream as ForwardStream;
pub use toolbox::{
    Found, InstallError, Installed, PluginRow, SearchPaths, SystemToolbox, Tool, ToolRow,
    ToolboxError, ToolboxHost, ToolboxReport,
};
pub use topology::{build_graph, layout, topology_view};
pub use web::git_host::{
    GITHUB_API, GitHostError, MemoryTokenStore, OsTokenStore, TokenStore, TokenStoreError,
};
pub use web::updates::{RELEASE_FEED_URL, RELEASES_PAGE, UpdateFailure, UpdateOutcome};
pub use web::{HttpClient, WebAnswer, WebClient, WebError};

pub use pods_usage::{NoUsage, PodsUsage};
pub use workload::WorkloadPreview;
pub use workload_logs::{
    LogPod, LogSource, MAX_LOG_CONTAINERS, WORKLOAD_TAIL, WorkloadLogStatus, WorkloadLogs,
};

/// One backend capability, as the app may list it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CapabilityInfo {
    /// The capability id, for example `k8s.listResource`.
    pub id: String,
    /// What the capability can do to a cluster (rule A4).
    pub risk: ActionRisk,
    /// Whether the backend registry itself stops this capability at a consent step. It also gates
    /// some writes and secret reads, so this can be true when `risk` alone would not require it.
    pub backend_requires_confirm: bool,
}

impl CapabilityInfo {
    /// Whether a call must pass the confirmation gate: when our rule (A4) or the backend says so.
    /// KubeCortex AI never confirms less than the backend registry does.
    pub fn needs_confirmation(&self) -> bool {
        self.backend_requires_confirm || self.risk.needs_confirmation()
    }
}

/// Every capability the backend registry (`kubecortex-registry`) registers, sorted by id (rule A7).
pub fn capabilities() -> Vec<CapabilityInfo> {
    let mut out: Vec<CapabilityInfo> = kubecortex_registry::capability_catalog()
        .into_iter()
        .map(|entry| CapabilityInfo {
            risk: risk_of(entry.read_only, entry.destructive),
            backend_requires_confirm: entry.requires_confirm,
            id: entry.id,
        })
        .collect();
    out.sort();
    out
}

/// Maps the registry's annotation flags to an [`ActionRisk`]. Destructive wins over read-only, so a
/// contradictory pair of flags never makes an action look safer than the backend marked it.
fn risk_of(read_only: bool, destructive: bool) -> ActionRisk {
    match (read_only, destructive) {
        (_, true) => ActionRisk::Destructive,
        (false, false) => ActionRisk::Write,
        (true, false) => ActionRisk::Read,
    }
}

/// The error a test double answers with when it does not serve a request. Test support (the
/// `unscripted_wave5!` macro uses it), not part of the API proper.
#[doc(hidden)]
pub fn unscripted_error(
    target: &kubecortex_core::ObjectRef,
    message: &str,
) -> kubecortex_core::QueryError {
    kubecortex_core::QueryError {
        kind: kubecortex_core::QueryErrorKind::Other,
        target: kubecortex_core::Target {
            context: target.context.clone(),
            namespace: target.namespace.clone(),
            kind: target.kind.as_str().to_owned(),
            name: Some(target.name.clone()),
        },
        message: message.to_owned(),
    }
}

/// The error a test double or a stub answers with when a Helm call is not served. Test support,
/// like [`unscripted_error`].
#[doc(hidden)]
pub fn unscripted_release_error(
    release: &kubecortex_core::ReleaseRef,
    message: &str,
) -> kubecortex_core::QueryError {
    kubecortex_core::QueryError {
        kind: kubecortex_core::QueryErrorKind::Other,
        target: helm::release_target(release),
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_the_core_resource_capabilities() {
        // provenance: observed in the KubeCortex desktop log at the pinned rev e46211d0
        // (2026-11-28), which named k8s.listResource and k8s.listNamespaces.
        let ids: Vec<String> = capabilities().into_iter().map(|c| c.id).collect();
        assert!(ids.iter().any(|id| id == "k8s.listResource"));
        assert!(ids.iter().any(|id| id == "k8s.listNamespaces"));
    }

    #[test]
    fn catalog_is_sorted() {
        // provenance: derived from rule A7 (deterministic output).
        let caps = capabilities();
        let mut sorted = caps.clone();
        sorted.sort();
        assert_eq!(caps, sorted);
    }

    #[test]
    fn every_destructive_capability_needs_confirmation() {
        // provenance: derived from rule A4: destructive actions are always confirmed.
        for cap in capabilities() {
            if cap.risk == ActionRisk::Destructive {
                assert!(cap.needs_confirmation(), "{} is not confirmed", cap.id);
            }
        }
    }

    #[test]
    fn backend_confirmation_is_never_dropped() {
        // provenance: derived from upstream CatalogEntry::requires_confirm docs (rev e46211d0):
        // mutating and sensitive-read capabilities are gated even when not destructive.
        for cap in capabilities() {
            if cap.backend_requires_confirm {
                assert!(cap.needs_confirmation(), "{} lost its confirmation", cap.id);
            }
        }
    }

    #[test]
    fn destructive_wins_over_read_only() {
        // provenance: derived from rule A4: a contradictory flag pair takes the higher risk.
        assert_eq!(risk_of(true, true), ActionRisk::Destructive);
        assert_eq!(risk_of(false, true), ActionRisk::Destructive);
        assert_eq!(risk_of(false, false), ActionRisk::Write);
        assert_eq!(risk_of(true, false), ActionRisk::Read);
    }
}
