//! The handle the app holds: requests return a [`Ticket`], watches return a [`Watch`], and both
//! are polled each frame. Nothing here blocks the caller (rule D1).

use crate::actions::ContextGate;
use crate::backend::{BackendError, ClusterBackend, Repaint, Slot, WatchSink};
use kubecortex_core::{
    Clock, ContextId, ContextInfo, DeploymentRow, NamespaceRow, NamespaceScope, NodeRow, PodRow,
    QueryResult,
};
use std::future::Future;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Why the API could not start.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The background runtime could not be created.
    #[error("could not start the background runtime: {0}")]
    Runtime(#[from] std::io::Error),
}

/// The app's one way to reach clusters (rules C2, C5). Owns the async runtime on background
/// threads (rule D1).
pub struct Api {
    runtime: Option<Runtime>,
    backend: Arc<dyn ClusterBackend>,
    clock: Arc<dyn Clock>,
    repaint: Repaint,
    /// Per-context epochs and protected flags: the confirmation gate's state (rules A4, A5).
    gate: Arc<ContextGate>,
    /// Debug pods owned by live node-shell sessions, so the leftover list leaves them out.
    owned_shells: Arc<Mutex<Vec<kubecortex_core::ObjectRef>>>,
    /// The image node shells run; empty means the default.
    node_shell_image: Mutex<String>,
    /// Where and how local terminal tabs run.
    local_terminal: Mutex<crate::LocalTerminalConfig>,
    /// Port forwards, oldest first, and the next id.
    forward_list: Mutex<Vec<crate::Forward>>,
    next_forward: AtomicU64,
    forward_recheck: Duration,
    /// One lock per Helm release, so two runs on a release never overlap inside this app.
    helm_locks:
        Mutex<std::collections::BTreeMap<kubecortex_core::ReleaseRef, Arc<tokio::sync::Mutex<()>>>>,
    /// The assistant, settings and lock (Wave 7).
    w7: wave7::Wave7,
    /// Replica counts seen while the app was open (Wave 11).
    scaling_history: Arc<Mutex<kubecortex_core::ReplicaRecorder>>,
    /// What the app saw objects change while it was open (Wave 37, the History tab).
    recorder: Arc<Mutex<crate::changes_log::ChangeRecorder>>,
    /// The saved changes behind the Timeline and the History tab (Wave 40).
    history: Arc<crate::history_store::HistoryStores>,
    /// The MCP server (P6); off until the user starts it.
    mcp: crate::mcp::state::McpState,
    /// Repositories linked to contexts for production pull requests (A11).
    production_repos: crate::production::LinkedRepos,
    /// Each context's metrics source (Wave 16).
    metrics_sources: metrics::MetricsSources,
    /// Each context's cost source as last asked (Wave 40, Insights).
    cost_sources: insights::CostSources,
    /// The history cache (Wave 17).
    metrics_cache: Arc<metrics_cache::RangeCache>,
    /// The keychain items of External URLs (Wave 36); the OS keychain, a map in tests.
    secret_items: Arc<dyn crate::external::secrets::Items>,
    /// The SRE agent's triage command runner (Wave 33).
    sre_triage: Arc<crate::sre::TriageService>,
    /// The SRE agent's state and store (Wave 34).
    sre_agent: sre_agent::SreAgent,
    /// The update check and the Git host token (Wave 36).
    web: web_hosts::WebState,
    live: Arc<dyn crate::live::LiveProbe>,
    /// The machine the Toolbox reads and installs on (Wave 36).
    toolbox: Arc<dyn crate::toolbox::ToolboxHost>,
    /// The app's own log (Wave 36); the process-wide one, a private one in tests.
    app_log: Arc<crate::applog::AppLog>,
}

impl Api {
    /// Starts the background runtime. Contacts no cluster (rule D6).
    ///
    /// # Errors
    ///
    /// [`ApiError::Runtime`] when the runtime's threads cannot be created.
    pub fn new(
        backend: Arc<dyn ClusterBackend>,
        clock: Arc<dyn Clock>,
        repaint: Repaint,
    ) -> Result<Self, ApiError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kubecortex-api")
            .enable_all()
            .build()?;
        Ok(Self {
            runtime: Some(runtime),
            backend,
            clock,
            repaint,
            gate: Arc::default(),
            owned_shells: Arc::default(),
            node_shell_image: Mutex::default(),
            local_terminal: Mutex::default(),
            forward_list: Mutex::default(),
            next_forward: AtomicU64::new(1),
            forward_recheck: crate::forward::DEFAULT_FORWARD_RECHECK,
            helm_locks: Mutex::default(),
            w7: wave7::Wave7::new(),
            scaling_history: scaling::new_history(),
            recorder: Arc::default(),
            history: Arc::default(),
            mcp: crate::mcp::state::McpState::default(),
            production_repos: crate::production::LinkedRepos::default(),
            metrics_sources: metrics::MetricsSources::default(),
            cost_sources: insights::CostSources::default(),
            metrics_cache: Arc::default(),
            secret_items: Arc::new(crate::external::secrets::OsItems),
            sre_triage: Arc::new(crate::sre::TriageService::from_process()),
            sre_agent: sre_agent::SreAgent::default(),
            web: web_hosts::WebState::real(),
            live: Arc::new(crate::live::NetProbe::new(crate::OfflineGate::new())),
            toolbox: Arc::new(crate::toolbox::SystemToolbox),
            app_log: crate::applog::global(),
        })
    }

    /// Keeps the saved history (the Timeline's changes and each History tab) in `dir`, one file
    /// per context. Without it changes are kept in memory for the session only. The files are read
    /// and written on the runtime when a context is recorded.
    #[must_use]
    pub fn with_history_dir(mut self, dir: &std::path::Path) -> Self {
        self.history = Arc::new(crate::history_store::HistoryStores::new(
            Some(dir.to_path_buf()),
            self.history.limits(),
        ));
        self
    }

    /// Replaces the retention and size cap of the saved history (tests use small ones).
    #[must_use]
    pub fn with_history_limits(mut self, limits: crate::history_store::Limits) -> Self {
        self.history = Arc::new(crate::history_store::HistoryStores::new(
            self.history.dir(),
            limits,
        ));
        self
    }

    /// An `Api` whose External URL secrets go to `items` (tests: a map, never the OS keychain).
    #[cfg(test)]
    pub(crate) fn with_secret_items(
        mut self,
        items: Arc<dyn crate::external::secrets::Items>,
    ) -> Self {
        self.secret_items = items;
        self
    }

    /// The time by the clock this `Api` was built with (rule C6). A caller stamps a request with
    /// it, so a screen's "Reading ... N s" counts from the request, not from the first frame.
    #[must_use]
    pub fn now(&self) -> std::time::SystemTime {
        self.clock.now()
    }

    fn handle(&self) -> Option<&tokio::runtime::Handle> {
        self.runtime.as_ref().map(Runtime::handle)
    }

    /// Lists kubeconfig contexts on a background thread.
    pub fn list_contexts(&self) -> Ticket<Result<Vec<ContextInfo>, BackendError>> {
        let (tx, rx) = oneshot::channel();
        if let Some(handle) = self.handle() {
            let backend = Arc::clone(&self.backend);
            let repaint = Arc::clone(&self.repaint);
            let _detached = handle.spawn_blocking(move || {
                let _span = tracing::info_span!("list_contexts").entered();
                // A send fails only when the ticket was dropped, and then nobody is waiting.
                let _ignored = tx.send(backend.list_contexts());
                repaint();
            });
        }
        Ticket { rx }
    }

    /// Starts watching the namespaces of `context`. Dropping the [`Watch`] stops it.
    pub fn watch_namespaces(&self, context: &ContextId) -> Watch<NamespaceRow> {
        let slot = Slot::new();
        let sink = self.sink(&slot);
        let fut = self.backend.watch_namespaces(context.clone(), sink.clone());
        let span = tracing::info_span!("watch", kind = "Namespace", context = %context);
        self.spawn_watch(slot, sink, fut, span)
    }

    /// Starts watching the pods of `context` in `scope`. Dropping the [`Watch`] stops it.
    pub fn watch_pods(&self, context: &ContextId, scope: NamespaceScope) -> Watch<PodRow> {
        let span = tracing::info_span!("watch", kind = "Pod", context = %context, scope = ?scope);
        self.watch_scope(scope, &span, |read, sink| {
            self.backend.watch_pods(context.clone(), read, sink)
        })
    }

    /// Starts watching the deployments of `context` in `scope`. Dropping the [`Watch`] stops it.
    pub fn watch_deployments(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> Watch<DeploymentRow> {
        let span =
            tracing::info_span!("watch", kind = "Deployment", context = %context, scope = ?scope);
        self.watch_scope(scope, &span, |read, sink| {
            self.backend.watch_deployments(context.clone(), read, sink)
        })
    }

    /// Starts watching the nodes of `context`. Dropping the [`Watch`] stops it.
    pub fn watch_nodes(&self, context: &ContextId) -> Watch<NodeRow> {
        let slot = Slot::new();
        let sink = self.sink(&slot);
        let span = tracing::info_span!("watch", kind = "Node", context = %context);
        let fut = self.backend.watch_nodes(context.clone(), sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }

    /// Runs `fut` on the runtime and returns a ticket for its answer; wakes the UI when done.
    fn spawn_ticket<T: Send + 'static>(
        &self,
        span: tracing::Span,
        fut: impl Future<Output = T> + Send + 'static,
    ) -> Ticket<T> {
        let (tx, rx) = oneshot::channel();
        if let Some(handle) = self.handle() {
            let repaint = Arc::clone(&self.repaint);
            let _detached = handle.spawn(tracing::Instrument::instrument(
                async move {
                    // A send fails only when the ticket was dropped, and then nobody is waiting.
                    let _ignored = tx.send(fut.await);
                    repaint();
                },
                span,
            ));
        }
        Ticket { rx }
    }

    fn sink<T>(&self, slot: &Arc<Slot<T>>) -> WatchSink<T> {
        WatchSink::new(
            Arc::clone(slot),
            Arc::clone(&self.clock),
            Arc::clone(&self.repaint),
        )
    }

    fn spawn_watch<T: Clone + Send + Sync + 'static>(
        &self,
        slot: Arc<Slot<T>>,
        sink: WatchSink<T>,
        fut: crate::backend::BoxFuture,
        span: tracing::Span,
    ) -> Watch<T> {
        let tasks = self.spawn_watch_task(sink, fut, span).into_iter().collect();
        Watch { slot, tasks }
    }

    /// Runs one backend watch on the runtime. When it ends, whatever it last showed is no
    /// longer live.
    fn spawn_watch_task<T: Clone + Send + Sync + 'static>(
        &self,
        sink: WatchSink<T>,
        fut: crate::backend::BoxFuture,
        span: tracing::Span,
    ) -> Option<JoinHandle<()>> {
        self.handle().map(|handle| {
            handle.spawn(tracing::Instrument::instrument(
                async move {
                    fut.await;
                    sink.dropped();
                },
                span,
            ))
        })
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.stop_all_forwards();
        if let Some(runtime) = self.runtime.take() {
            // Never wait on the UI thread for background tasks to finish (rule D1).
            runtime.shutdown_background();
        }
    }
}

/// What polling a [`Ticket`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum TicketPoll<T> {
    /// Not finished yet.
    Pending,
    /// Finished. Returned once; later polls return [`TicketPoll::Lost`].
    Ready(T),
    /// The request will never answer: it was already taken, or the runtime shut down.
    Lost,
}

/// A pending answer to one request, polled each frame (rule D1).
#[derive(Debug)]
pub struct Ticket<T> {
    rx: oneshot::Receiver<T>,
}

impl<T> Ticket<T> {
    /// Checks for the answer without waiting.
    pub fn poll(&mut self) -> TicketPoll<T> {
        match self.rx.try_recv() {
            Ok(value) => TicketPoll::Ready(value),
            Err(oneshot::error::TryRecvError::Empty) => TicketPoll::Pending,
            Err(oneshot::error::TryRecvError::Closed) => TicketPoll::Lost,
        }
    }
}

/// A running watch. Dropping it cancels the watch (rule D4).
pub struct Watch<T> {
    slot: Arc<Slot<T>>,
    /// One task per backend watch; a merged list (Roles) has two.
    tasks: Vec<JoinHandle<()>>,
}

impl<T> Watch<T> {
    /// The latest result, or `None` while the first one has not arrived (connecting).
    pub fn latest(&self) -> Option<Arc<QueryResult<Vec<T>>>> {
        self.slot.latest()
    }

    /// Goes up by one each time the result changes, so a screen can skip unchanged frames.
    pub fn generation(&self) -> u64 {
        self.slot.generation()
    }
}

impl<T> Drop for Watch<T> {
    fn drop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

mod actions;
mod ai_cli;
mod apply;
mod delivery;
mod delivery_actions;
mod delivery_argo_w29;
pub use ai_cli::{AiCliDetection, AiCliFiles, AiCliFound, AiCliMcp, AiCliOpened, AiCliRequest};
pub use delivery::ATTENTION_AFTER;
pub use delivery_actions::{DeliveryPlan, DeliveryPrepareError};
pub use mcp::{McpPlan, McpPlanKind, McpReview, McpToolInfo};
pub use mcp_clients::McpRevoked;
#[cfg(any(unix, test))]
pub(crate) use mcp_reads::read_more;
pub use path::LiveTarget;
pub use sre_agent::{
    CoverageGap, SreAgentStatus, SreCoverage, SreMuteError, SreRun, needs_attention,
};
mod delivery_watch;
pub use delivery_watch::MappedWatch;
mod derived;
mod esync;
mod history;
mod path;
mod problems_view;
pub use problems_view::ProblemReads;
mod certs;
mod checks;
mod compare;
mod hooks;
mod insights;
pub use insights::CostSourceView;
mod permissions;
mod upgrade;
pub use certs::CertificateReads;
pub use compare::{CompareAnswer, CompareError};
pub use permissions::{AccessView, ReviewView};
pub use upgrade::UpgradeReads;
mod forwards;
mod helm;
mod net;
mod production;
mod scaling;
mod sre_agent;
mod terminals;
mod triage;
pub use derived::ProblemSources;
pub(crate) use derived::{ProblemResults, problems_of};
mod wave7;
mod workload_actions;
pub use wave7::ProposalReview;
mod details;
mod kinds;
mod mcp;
mod mcp_clients;
#[cfg(any(unix, test))]
mod mcp_reads;
mod merge;
mod merge_patch;
mod metrics;
mod metrics_cache;
mod metrics_external;
mod metrics_objects;
mod toolbox_api;
mod traffic;
mod web_hosts;
pub use metrics::{NO_POD_FS, POD_CHARTS, POD_IO_CHARTS, PodHistory, TAB_QUERIES};
pub use metrics_cache::{Fetched, MAX_IN_FLIGHT};
pub use metrics_external::ExternalSaveError;
pub use metrics_objects::{
    NO_VOLUME_STATS, NODE_CHARTS, ObjectBody, ObjectHistory, PVC_CHARTS, WORKLOAD_CHARTS,
    no_pod_owner_reason,
};
pub use traffic::TRAFFIC_TILES;
pub use web_hosts::{UPDATE_INTERVAL_SECS, update_due};
mod nav_counts;
mod ops;
mod overview;
mod overview_capacity;
mod overview_counts;
pub use nav_counts::{PodsNotReady, event_warnings, nodes_not_ready, pods_not_ready};
pub use overview::{KindSource, OverviewSources};
mod reads;
mod reveal;
mod several;
mod several_rows;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod test_support_free;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_ai_tools;
#[cfg(test)]
mod tests_apply;
#[cfg(test)]
mod tests_certs;
#[cfg(test)]
mod tests_delivery;
#[cfg(feature = "fixtures")]
#[cfg(test)]
mod tests_delivery_engine;
#[cfg(test)]
mod tests_delivery_w30;
#[cfg(test)]
mod tests_esync;
#[cfg(test)]
mod tests_forwards;
#[cfg(test)]
mod tests_helm;
#[cfg(test)]
mod tests_insights;
#[cfg(test)]
mod tests_kinds;
#[cfg(test)]
mod tests_mcp;
#[cfg(test)]
mod tests_mcp_channel;
#[cfg(test)]
mod tests_mcp_clients;
#[cfg(test)]
mod tests_mcp_sre;
#[cfg(test)]
mod tests_metrics;
#[cfg(test)]
mod tests_metrics_external;
#[cfg(all(test, feature = "fixtures"))]
mod tests_metrics_objects;
#[cfg(test)]
mod tests_net;
#[cfg(all(test, feature = "fixtures"))]
mod tests_ops;
#[cfg(test)]
mod tests_overview;
#[cfg(test)]
mod tests_path;
#[cfg(test)]
mod tests_permissions;
#[cfg(test)]
mod tests_production;
#[cfg(test)]
mod tests_reveal;
#[cfg(test)]
mod tests_scaling;
#[cfg(test)]
mod tests_several;
#[cfg(test)]
mod tests_sre_agent;
#[cfg(test)]
mod tests_streams;
#[cfg(test)]
mod tests_terminals;
#[cfg(test)]
mod tests_timeline;
#[cfg(all(test, feature = "fixtures"))]
mod tests_traffic;
#[cfg(test)]
#[cfg(unix)]
mod tests_triage;
#[cfg(test)]
mod tests_upgrade;
#[cfg(test)]
mod tests_wave7;
#[cfg(test)]
mod tests_wave7_cd;
#[cfg(all(test, feature = "fixtures"))]
mod tests_workload;
#[cfg(test)]
mod tests_workloads;
