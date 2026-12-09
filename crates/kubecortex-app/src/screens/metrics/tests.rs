//! The rig the Wave 17 Metrics tab tests share (node, workload and claim; `tests_node.rs`,
//! `tests_workload.rs`, `tests_claim.rs`): the app on `staging-eu` over `FixtureBackend` with a
//! Prometheus scenario, a screen opened from the sidebar, a row opened with Enter, its Metrics
//! tab, and a backend that holds, loses or refuses one kind of call (loading, lost, not read).
//! Rows are fictional (rule E7).

use crate::app::App;
use crate::app::Services;
use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::shell::ClockZone;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{
    BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, PromAnswer, PromScenario,
    RangeReply, SettingsStore, WatchSink, mock_kube_prom,
};
use kubecortex_core::{
    Action, ActionOutcome, ApiGroupKinds, ContextId, CrdKind, CustomList, DeploymentRow, DryRun,
    EventRow, KindDetail, KindRow, MetricQuery, MetricRange, MetricTarget, MetricsSource,
    NamespaceRow, NodeRow, NodeUsage, ObjectRef, PodDetail, PodRow, PrometheusCandidate,
    PrometheusEndpoint, QueryError, QueryErrorKind, QueryResult, ReadScope, ResourceKind,
    SecretRow, Settings, Target,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The mock's source line on `staging-eu`.
pub(super) const PROXY_SOURCE: &str =
    "Source: Prometheus monitoring/kube-prom-prometheus, via the API server proxy";

/// Whether any node's name or value contains `text` (source lines repeat per chart).
pub(super) fn any(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// How many nodes' name or value contains `text`.
pub(super) fn count(h: &H, text: &str) -> usize {
    h.query_all_by_label_contains(text).count()
}

/// Steps until `text` shows.
pub(super) fn wait_for(h: &mut H, text: &str) {
    wait_until(h, text, |h| any(h, text));
}

/// Settings where `staging-eu` uses the demo's one Prometheus (kube-prom), already confirmed.
pub(super) fn used() -> Settings {
    with_source(MetricsSource::use_candidate(&mock_kube_prom()))
}

/// Settings where the user turned the metrics source off on `staging-eu`.
pub(super) fn off() -> Settings {
    with_source(MetricsSource::Off)
}

fn with_source(source: MetricsSource) -> Settings {
    let mut settings = Settings::default();
    settings
        .metrics_sources
        .insert("staging-eu".to_owned(), source);
    settings
}

/// The demo scenario with `services/proxy` forbidden (the API server answered 403).
pub(super) fn forbidden() -> PromScenario {
    PromScenario {
        proxy: PromAnswer::Forbidden(
            "services \"kube-prom-prometheus:9090\" is forbidden".to_owned(),
        ),
        ..PromScenario::demo()
    }
}

/// The app on `staging-eu` over `backend`, with `settings` in the store and the test clock at
/// the fixture epoch (08:00:00 UTC).
pub(super) fn app_over(
    backend: Arc<dyn ClusterBackend>,
    settings: Settings,
) -> (H, Arc<TestClock>) {
    app_sized(backend, settings, WIDE)
}

/// [`app_over`] in a window of `size` (a tall one shows the second row of charts).
pub(super) fn app_sized(
    backend: Arc<dyn ClusterBackend>,
    settings: Settings,
    size: egui::Vec2,
) -> (H, Arc<TestClock>) {
    let clock = Arc::new(TestClock::default());
    let app = App::with_services(
        backend,
        clock.clone(),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, size);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    (h, clock)
}

/// The demo with `prom` as `staging-eu`'s Prometheus and metrics-server running.
pub(super) fn demo(prom: &PromScenario) -> Arc<dyn ClusterBackend> {
    Arc::new(FixtureBackend::demo_with_prometheus(Some(prom), true))
}

/// Opens `screen` from the sidebar, then `row` with Enter, then its Metrics tab.
pub(super) fn open_metrics(h: &mut H, screen: &str, row: &str) {
    // The sidebar scrolls: bring the entry into view first (Volume claims is below the fold).
    h.get_all_by_label(screen)
        .next()
        .unwrap_or_else(|| panic!("a {screen} entry in the sidebar"))
        .scroll_to_me();
    h.run_steps(3);
    h.get_all_by_label(screen)
        .next()
        .unwrap_or_else(|| panic!("a {screen} entry in the sidebar"))
        .click();
    wait_until(h, row, |h| h.query_all_by_label(row).next().is_some());
    h.get_all_by_label(row)
        .next()
        .unwrap_or_else(|| panic!("the row {row}"))
        .click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(h, "the Metrics tab", |h| {
        h.query_by_label("Metrics tab").is_some()
    });
    h.get_by_label("Metrics tab").click();
    h.run_steps(2);
}

/// Presses the range `label` on the picker (`15 m`, `1 h`, `6 h`, `24 h`, `7 d`), once the tab
/// has drawn it (on a loaded machine the tab can take more than the steps `open_metrics` runs).
pub(super) fn pick(h: &mut H, label: &str) {
    wait_until(h, label, |h| h.query_by_label(label).is_some());
    // The picker sits below the Traffic section on a workload (Wave 38), whose answer changes the
    // height above it: click once the button has stopped moving, or the click can land beside it.
    let mut last = h.get_by_label(label).rect();
    let mut still = 0;
    let started = std::time::Instant::now();
    while still < 20 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let now = h.get_by_label(label).rect();
        still = if now == last { still + 1 } else { 0 };
        last = now;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{label} kept moving"
        );
    }
    h.get_by_label(label).click();
    h.run_steps(2);
}

/// What [`Rigged`] changes in the fixture's answers.
#[derive(Clone, Copy)]
pub(super) enum Rig {
    /// Every Prometheus range query is held open (the loading states).
    HoldRanges,
    /// Every range task dies before it answers, so its ticket is lost (o01).
    LoseRanges,
    /// The API refuses the workload's owners and pods, and the claim's facts (o02, o04).
    RefuseObjects,
    /// metrics-server's node read fails (o03).
    RefuseNodeMetrics,
    /// Nothing is changed; only [`Rigged`]'s `hold` switch can hold the range queries.
    RefuseNone,
}

/// The fixture with one kind of call held, lost or refused; everything else is the fixture's.
pub(super) struct Rigged {
    inner: FixtureBackend,
    rig: Rig,
    /// While set, every Prometheus range query waits to answer (a switch the test flips, so one
    /// range can answer and the next be left waiting, then be let go).
    hold: Arc<AtomicBool>,
    /// While set, every Prometheus range task dies before it answers (its ticket is lost).
    lose: Arc<AtomicBool>,
}

/// The demo with `prom`, whose range queries answer until the returned switch is set, and are
/// held open while it is.
pub(super) fn switched(prom: &PromScenario) -> (Arc<dyn ClusterBackend>, Arc<AtomicBool>) {
    let (backend, hold, _) = switched_with_loss(prom);
    (backend, hold)
}

/// [`switched`], and a second switch: while it is set, a range query's task dies, so its ticket
/// is lost (a re-read that never answers, as a restart of the runtime would leave it).
pub(super) fn switched_with_loss(
    prom: &PromScenario,
) -> (Arc<dyn ClusterBackend>, Arc<AtomicBool>, Arc<AtomicBool>) {
    let (hold, lose) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let backend = Arc::new(Rigged {
        inner: FixtureBackend::demo_with_prometheus(Some(prom), true),
        rig: Rig::RefuseNone,
        hold: hold.clone(),
        lose: lose.clone(),
    });
    (backend, hold, lose)
}

/// The demo with `prom`, its range queries held.
pub(super) fn holding_ranges(prom: &PromScenario) -> Arc<dyn ClusterBackend> {
    rigged(prom, Rig::HoldRanges)
}

/// The demo with `prom` and `rig`.
pub(super) fn rigged(prom: &PromScenario, rig: Rig) -> Arc<dyn ClusterBackend> {
    Arc::new(Rigged {
        inner: FixtureBackend::demo_with_prometheus(Some(prom), true),
        rig,
        hold: Arc::default(),
        lose: Arc::default(),
    })
}

fn refused<T>(object: &ObjectRef, what: &str) -> BoxFuture<QueryResult<T>>
where
    T: Send + 'static,
{
    let error = QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: object.context.clone(),
            namespace: object.namespace.clone(),
            kind: what.to_owned(),
            name: None,
        },
        message: format!("{what} is forbidden: the API server answered 403"),
    };
    Box::pin(std::future::ready(QueryResult::Error(error)))
}

impl ClusterBackend for Rigged {
    // The wave 4 reads by hand, not `delegate_wave4_reads!`, so `node_metrics` can be refused.
    fn watch_kind(
        &self,
        context: ContextId,
        kind: ResourceKind,
        scope: ReadScope,
        sink: WatchSink<KindRow>,
    ) -> BoxFuture {
        self.inner.watch_kind(context, kind, scope, sink)
    }
    fn get_kind_detail(&self, target: &ObjectRef) -> BoxFuture<QueryResult<KindDetail>> {
        self.inner.get_kind_detail(target)
    }
    fn watch_secrets(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<SecretRow>,
    ) -> BoxFuture {
        self.inner.watch_secrets(context, scope, sink)
    }
    fn get_secret(&self, target: &ObjectRef) -> BoxFuture<QueryResult<SecretRow>> {
        self.inner.get_secret(target)
    }
    fn discover(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>> {
        self.inner.discover(context)
    }
    fn watch_custom(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<CustomList>,
    ) -> BoxFuture {
        self.inner.watch_custom(context, crd, scope, sink)
    }
    fn node_metrics(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<NodeUsage>>> {
        match self.rig {
            Rig::RefuseNodeMetrics => {
                let error = QueryError {
                    kind: QueryErrorKind::Other,
                    target: Target {
                        context: context.clone(),
                        namespace: None,
                        kind: "nodes.metrics.k8s.io".to_owned(),
                        name: None,
                    },
                    message: "the metrics API answered 503: service unavailable".to_owned(),
                };
                Box::pin(std::future::ready(QueryResult::Error(error)))
            }
            Rig::HoldRanges | Rig::LoseRanges | Rig::RefuseObjects | Rig::RefuseNone => {
                self.inner.node_metrics(context)
            }
        }
    }
    fn server_version(&self, context: &ContextId) -> BoxFuture<QueryResult<String>> {
        self.inner.server_version(context)
    }
    kubecortex_api::delegate_reveal!(self, inner);
    kubecortex_api::delegate_wave5!(self, inner);
    kubecortex_api::delegate_wave6!(self, inner);

    fn list_contexts(
        &self,
    ) -> Result<Vec<kubecortex_core::ContextInfo>, kubecortex_api::BackendError> {
        self.inner.list_contexts()
    }
    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        self.inner.watch_namespaces(context, sink)
    }
    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        self.inner.watch_pods(context, scope, sink)
    }
    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        self.inner.prepare(action, target)
    }
    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        self.inner.execute(action, target, resource_version)
    }
    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        self.inner.get_pod(context, namespace, name)
    }
    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        self.inner.get_yaml(target)
    }
    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        self.inner.watch_events(context, scope, involved, sink)
    }
    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        self.inner.watch_deployments(context, scope, sink)
    }
    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        self.inner.watch_nodes(context, sink)
    }
    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        self.inner.stream_logs(request, sink)
    }
    fn prometheus_discover(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<PrometheusCandidate>>> {
        self.inner.prometheus_discover(context)
    }
    fn prometheus_check(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
    ) -> BoxFuture<QueryResult<kubecortex_api::SourceCheck>> {
        self.inner.prometheus_check(context, endpoint)
    }
    fn prometheus_probe(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
        queries: Vec<MetricQuery>,
    ) -> BoxFuture<QueryResult<kubecortex_api::ProbeVerdict>> {
        self.inner.prometheus_probe(context, endpoint, queries)
    }
    fn prometheus_query_range(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
        query: MetricQuery,
        target: MetricTarget,
        range: MetricRange,
    ) -> BoxFuture<QueryResult<RangeReply>> {
        if self.lose.load(Ordering::SeqCst) {
            return Box::pin(async { panic!("fixture: the range task dies") });
        }
        if self.hold.load(Ordering::SeqCst) {
            // Held while the switch is set; the answer is the fixture's once it is cleared.
            let hold = self.hold.clone();
            let answer = self
                .inner
                .prometheus_query_range(context, endpoint, query, target, range);
            return Box::pin(async move {
                std::future::poll_fn(|cx| {
                    if hold.load(Ordering::SeqCst) {
                        cx.waker().wake_by_ref();
                        std::task::Poll::Pending
                    } else {
                        std::task::Poll::Ready(())
                    }
                })
                .await;
                answer.await
            });
        }
        match self.rig {
            Rig::HoldRanges => Box::pin(std::future::pending()),
            // The task dies before it answers, so the ticket's sender is dropped.
            Rig::LoseRanges => Box::pin(async { panic!("fixture: the range task dies") }),
            Rig::RefuseObjects | Rig::RefuseNodeMetrics | Rig::RefuseNone => self
                .inner
                .prometheus_query_range(context, endpoint, query, target, range),
        }
    }
    fn pod_usage_now(&self, pod: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PodUsage>> {
        self.inner.pod_usage_now(pod)
    }
    fn workload_pods(
        &self,
        workload: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::WorkloadResolution>> {
        match self.rig {
            Rig::RefuseObjects => refused(workload, "replicasets"),
            Rig::HoldRanges | Rig::LoseRanges | Rig::RefuseNodeMetrics | Rig::RefuseNone => {
                self.inner.workload_pods(workload)
            }
        }
    }
    fn pvc_facts(&self, claim: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PvcFacts>> {
        match self.rig {
            Rig::RefuseObjects => refused(claim, "persistentvolumeclaims"),
            Rig::HoldRanges | Rig::LoseRanges | Rig::RefuseNodeMetrics | Rig::RefuseNone => {
                self.inner.pvc_facts(claim)
            }
        }
    }
}
