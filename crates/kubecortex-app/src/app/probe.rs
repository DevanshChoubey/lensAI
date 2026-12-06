//! A test double that counts what the Wave 4 wiring opens: which watches are alive right now and
//! how many reads were made. It wraps the fixture backend and changes nothing it answers, so a
//! test can say "the watch was opened on visit and dropped on leave" from what the backend saw,
//! not from timing (rule D4).

use super::App;
use super::tests::{TestClock, has_label, wait_until};
use crate::shell::ClockZone;
use egui_kittest::Harness;
use kubecortex_api::{BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, WatchSink};
use kubecortex_core::{
    Action, ActionOutcome, ContextId, ContextInfo, CrdKind, CustomList, DeploymentRow, DryRun,
    EventRow, KindRow, NamespaceRow, NodeRow, ObjectRef, PodDetail, PodRow, QueryError,
    QueryResult, ReadScope, ResourceKind, SecretRow,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What the backend has seen, shared with the test.
#[derive(Default)]
pub(crate) struct Live {
    kinds: Mutex<BTreeMap<(String, ResourceKind), usize>>,
    /// How many generic-list watches were opened in all.
    pub(crate) kind_opens: AtomicUsize,
    secrets: AtomicUsize,
    custom: AtomicUsize,
    /// How many `node_metrics` reads were made.
    pub(crate) metrics_reads: AtomicUsize,
    /// How many `discover` reads were made.
    pub(crate) discovers: AtomicUsize,
    /// How many `get_kind_detail` reads were made.
    pub(crate) details: AtomicUsize,
    /// How many `server_version` reads were made.
    pub(crate) versions: AtomicUsize,
}

impl Live {
    /// The (context, kind) pairs with a watch running now, in order.
    pub(crate) fn kinds(&self) -> Vec<(String, ResourceKind)> {
        let map = self.kinds.lock().expect("the probe's lock");
        map.iter()
            .filter(|(_, n)| **n > 0)
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// How many watches of `kind` run now, in every context.
    pub(crate) fn watches(&self, kind: ResourceKind) -> usize {
        let map = self.kinds.lock().expect("the probe's lock");
        let of = map.iter().filter(|((_, k), _)| *k == kind);
        of.map(|(_, n)| *n).sum()
    }

    /// Whether a Secrets watch is running now.
    pub(crate) fn secrets(&self) -> bool {
        self.secrets.load(Ordering::SeqCst) > 0
    }

    /// Whether a custom-kind watch is running now.
    pub(crate) fn custom(&self) -> bool {
        self.custom.load(Ordering::SeqCst) > 0
    }

    /// The number of `node_metrics` reads so far.
    pub(crate) fn metrics(&self) -> usize {
        self.metrics_reads.load(Ordering::SeqCst)
    }
}

enum Which {
    Kind(String, ResourceKind),
    Secrets,
    Custom,
}

/// Counts a watch as alive until its future is dropped.
struct Alive {
    live: Arc<Live>,
    which: Which,
}

impl Alive {
    fn new(live: &Arc<Live>, which: Which) -> Self {
        match &which {
            Which::Kind(context, kind) => {
                live.kind_opens.fetch_add(1, Ordering::SeqCst);
                *live
                    .kinds
                    .lock()
                    .expect("the probe's lock")
                    .entry((context.clone(), *kind))
                    .or_default() += 1;
            }
            Which::Secrets => {
                live.secrets.fetch_add(1, Ordering::SeqCst);
            }
            Which::Custom => {
                live.custom.fetch_add(1, Ordering::SeqCst);
            }
        }
        Self {
            live: Arc::clone(live),
            which,
        }
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        match &self.which {
            Which::Kind(context, kind) => {
                let key = (context.clone(), *kind);
                if let Some(n) = self
                    .live
                    .kinds
                    .lock()
                    .expect("the probe's lock")
                    .get_mut(&key)
                {
                    *n = n.saturating_sub(1);
                }
            }
            Which::Secrets => {
                self.live.secrets.fetch_sub(1, Ordering::SeqCst);
            }
            Which::Custom => {
                self.live.custom.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
}

/// The fixture backend, with counters on the Wave 4 reads.
pub(crate) struct Probe {
    inner: FixtureBackend,
    live: Arc<Live>,
}

impl Probe {
    /// A probe over `inner` and what it will count.
    pub(crate) fn new(inner: FixtureBackend) -> (Self, Arc<Live>) {
        let live = Arc::new(Live::default());
        let probe = Self {
            inner,
            live: Arc::clone(&live),
        };
        (probe, live)
    }

    fn counted(&self, which: Which, inner: BoxFuture) -> BoxFuture {
        let alive = Alive::new(&self.live, which);
        Box::pin(async move {
            let _alive = alive;
            inner.await;
        })
    }
}

impl ClusterBackend for Probe {
    kubecortex_api::delegate_reveal!(self, inner);
    kubecortex_api::delegate_wave5!(self, inner);
    kubecortex_api::delegate_wave6!(self, inner);

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, kubecortex_api::BackendError> {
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
    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        self.inner.stream_logs(request, sink)
    }
    fn watch_kind(
        &self,
        context: ContextId,
        kind: ResourceKind,
        scope: ReadScope,
        sink: WatchSink<KindRow>,
    ) -> BoxFuture {
        let which = Which::Kind(context.0.clone(), kind);
        let inner = self.inner.watch_kind(context, kind, scope, sink);
        self.counted(which, inner)
    }
    fn get_kind_detail(
        &self,
        target: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::KindDetail>> {
        self.live.details.fetch_add(1, Ordering::SeqCst);
        self.inner.get_kind_detail(target)
    }
    fn object_details(
        &self,
        target: &kubecortex_core::DetailsTarget,
    ) -> BoxFuture<QueryResult<kubecortex_core::ObjectDetails>> {
        self.inner.object_details(target)
    }
    fn watch_secrets(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<SecretRow>,
    ) -> BoxFuture {
        let inner = self.inner.watch_secrets(context, scope, sink);
        self.counted(Which::Secrets, inner)
    }
    fn get_secret(&self, target: &ObjectRef) -> BoxFuture<QueryResult<SecretRow>> {
        self.inner.get_secret(target)
    }
    fn discover(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::ApiGroupKinds>>> {
        self.live.discovers.fetch_add(1, Ordering::SeqCst);
        self.inner.discover(context)
    }
    fn watch_custom(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<CustomList>,
    ) -> BoxFuture {
        let inner = self.inner.watch_custom(context, crd, scope, sink);
        self.counted(Which::Custom, inner)
    }
    fn node_metrics(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeUsage>>> {
        self.live.metrics_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.node_metrics(context)
    }
    fn server_version(&self, context: &ContextId) -> BoxFuture<QueryResult<String>> {
        self.live.versions.fetch_add(1, Ordering::SeqCst);
        self.inner.server_version(context)
    }
}

/// The app over a probed demo fixture, with a clock the test moves.
pub(crate) fn probed(size: egui::Vec2) -> (Harness<'static, App>, Arc<TestClock>, Arc<Live>) {
    let (probe, live) = Probe::new(FixtureBackend::demo());
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(probe), clock.clone(), Arc::new(|| {})).with_zone(ClockZone::Utc);
    let h = Harness::builder().with_size(size).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                app.show(ui);
            }
        },
        app,
    );
    (h, clock, live)
}

/// Opens `staging-eu` (Alt+2) and waits for its namespaces.
pub(crate) fn open_staging(h: &mut Harness<'static, App>) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
}
