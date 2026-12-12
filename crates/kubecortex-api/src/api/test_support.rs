//! Shared helpers for the fixture-driven `Api` tests: a spying wrapper around
//! [`FixtureBackend`], a fixed clock and ticket waiting. Hermetic: no network, no wall-clock
//! expectations (rule E4); the deadlines only bound the tests.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::api_over;
use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::fixture_backend::{
    self, ActionBehavior, FixtureBackend, LogStep, RevealBehavior, Scenario, Step,
};
use crate::logs::{LogRequest, LogSink};
use kubecortex_core::{
    Action, ActionOutcome, ContextId, ContextInfo, DeploymentRow, DryRun, EventRow, NamespaceRow,
    NodeRow, ObjectRef, PodDetail, PodRow, QueryError, QueryResult, ReadScope, ResourceKind,
    ResultScope,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Sets a flag when dropped.
struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Takes one Pods watch off the list of the running ones when dropped.
struct Running(Arc<Mutex<Vec<ReadScope>>>, ReadScope);

impl Drop for Running {
    fn drop(&mut self) {
        let mut live = self.0.lock().unwrap();
        if let Some(at) = live.iter().position(|s| *s == self.1) {
            live.remove(at);
        }
    }
}

/// Delegates everything to a [`FixtureBackend`] and records what the gate let through.
pub(super) struct Spy {
    inner: FixtureBackend,
    /// How many times `execute` was called.
    pub(super) executes: AtomicUsize,
    /// How many times `reveal_secret_key` was called.
    pub(super) reveals: AtomicUsize,
    /// The resource versions `execute` was called with.
    pub(super) versions: Mutex<Vec<String>>,
    /// Set when a log stream's backend future is dropped.
    pub(super) log_future_dropped: Arc<AtomicBool>,
    /// The scopes of the Pods watches that run now, in the order they started.
    pub(super) live_pods: Arc<Mutex<Vec<ReadScope>>>,
    /// Counts of the Wave 5 calls the gate let through.
    pub(super) wave5: Wave5Calls,
    /// How many times `get_yaml` was called (Wave 40: a refused Compare reads nothing).
    pub(super) yaml_reads: AtomicUsize,
}

/// How many times each Wave 5 backend call was made.
#[derive(Default)]
pub(super) struct Wave5Calls {
    pub(super) dry_runs: AtomicUsize,
    pub(super) replaces: AtomicUsize,
    pub(super) execs: AtomicUsize,
    /// Real creates only; a dry run of the create is not counted.
    pub(super) pod_creates: AtomicUsize,
    pub(super) pod_deletes: AtomicUsize,
    pub(super) port_forwards: AtomicUsize,
    /// Action dry runs (`prepare`), counted for the A11 tests.
    pub(super) prepares: AtomicUsize,
    /// The pod port the last `port_forward` was asked for.
    pub(super) last_forward_port: AtomicUsize,
}

impl Spy {
    /// Every `(pod, program)` a shell exec asked the fixture for, in order.
    pub(super) fn exec_attempts(&self) -> Vec<(String, String)> {
        self.inner.exec_attempts()
    }
}

impl ClusterBackend for Spy {
    crate::delegate_wave4_reads!(self, inner);
    crate::delegate_wave6!(self, inner);

    fn replace_dry_run(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<crate::ReplacePreview, QueryError>> {
        self.wave5.dry_runs.fetch_add(1, Ordering::SeqCst);
        self.inner.replace_dry_run(target, yaml, resource_version)
    }

    fn replace(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<crate::ReplaceOutcome> {
        self.wave5.replaces.fetch_add(1, Ordering::SeqCst);
        self.inner.replace(target, yaml, resource_version)
    }

    fn exec(
        &self,
        request: crate::ExecRequest,
        io: crate::TermIo,
    ) -> BoxFuture<Result<(), QueryError>> {
        self.wave5.execs.fetch_add(1, Ordering::SeqCst);
        self.inner.exec(request, io)
    }

    fn create_node_shell_pod(
        &self,
        spec: &crate::NodeShellSpec,
        dry_run: bool,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        if !dry_run {
            self.wave5.pod_creates.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.create_node_shell_pod(spec, dry_run)
    }

    fn delete_node_shell_pod(&self, pod: &ObjectRef) -> BoxFuture<Result<(), QueryError>> {
        self.wave5.pod_deletes.fetch_add(1, Ordering::SeqCst);
        self.inner.delete_node_shell_pod(pod)
    }

    fn list_node_shell_pods(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeShellPod>>> {
        self.inner.list_node_shell_pods(context)
    }

    fn forward_pods(
        &self,
        target: &ObjectRef,
        remote_port: u16,
    ) -> BoxFuture<Result<Vec<crate::ForwardPod>, QueryError>> {
        self.inner.forward_pods(target, remote_port)
    }

    fn port_forward(
        &self,
        pod: &ObjectRef,
        remote_port: u16,
        stream: crate::ForwardStream,
    ) -> BoxFuture<Result<(), QueryError>> {
        self.wave5.port_forwards.fetch_add(1, Ordering::SeqCst);
        self.wave5
            .last_forward_port
            .store(usize::from(remote_port), Ordering::SeqCst);
        self.inner.port_forward(pod, remote_port, stream)
    }

    fn prepare_reveal(
        &self,
        target: &ObjectRef,
        key: &str,
    ) -> BoxFuture<Result<crate::RevealCheck, QueryError>> {
        self.inner.prepare_reveal(target, key)
    }

    fn reveal_secret_key(
        &self,
        target: &ObjectRef,
        key: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<kubecortex_core::SecretValue, QueryError>> {
        self.reveals.fetch_add(1, Ordering::SeqCst);
        self.inner.reveal_secret_key(target, key, resource_version)
    }

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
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
        self.live_pods.lock().unwrap().push(scope.clone());
        let running = Running(Arc::clone(&self.live_pods), scope.clone());
        let fut = self.inner.watch_pods(context, scope, sink);
        Box::pin(async move {
            let _running = running;
            fut.await;
        })
    }

    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        self.wave5.prepares.fetch_add(1, Ordering::SeqCst);
        self.inner.prepare(action, target)
    }

    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        self.executes.fetch_add(1, Ordering::SeqCst);
        self.versions
            .lock()
            .unwrap()
            .push(resource_version.to_owned());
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
        self.yaml_reads.fetch_add(1, Ordering::SeqCst);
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
        let flag = DropFlag(Arc::clone(&self.log_future_dropped));
        let fut = self.inner.stream_logs(request, sink);
        Box::pin(async move {
            let _flag = flag;
            fut.await;
        })
    }
}

pub(super) fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// `payments/api-1` on the given context.
pub(super) fn pod_ref(context: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(context),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: "api-1".to_owned(),
    }
}

/// Two contexts, `staging-eu` and `prod-payments`, each with pod `payments/api-1`; actions end
/// as `behavior` says. `logs` is the log script for that pod on `staging-eu`.
pub(super) fn api_with(behavior: &ActionBehavior, logs: Vec<LogStep>) -> (Api, Arc<Spy>) {
    let pods = vec![fixture_backend::pod(
        "payments",
        "api-1",
        "Running",
        (1, 1),
        0,
        Some("node-a"),
        Duration::from_hours(1),
    )];
    let scenario = |logs: Vec<LogStep>| Scenario {
        pods: vec![Step::Rows(pods.clone(), ResultScope::Complete), Step::Hang],
        logs: BTreeMap::from([(("payments".to_owned(), "api-1".to_owned()), logs)]),
        actions: behavior.clone(),
        ..Scenario::default()
    };
    let backend = Arc::new(Spy {
        inner: FixtureBackend::new(vec![
            (
                fixture_backend::context_info("staging-eu", "kubeconfig", true),
                scenario(logs),
            ),
            (
                fixture_backend::context_info("prod-payments", "kubeconfig", false),
                scenario(Vec::new()),
            ),
        ]),
        executes: AtomicUsize::new(0),
        reveals: AtomicUsize::new(0),
        versions: Mutex::new(Vec::new()),
        log_future_dropped: Arc::new(AtomicBool::new(false)),
        live_pods: Arc::default(),
        wave5: Wave5Calls::default(),
        yaml_reads: AtomicUsize::new(0),
    });
    (
        api_over(Arc::clone(&backend) as Arc<dyn ClusterBackend>),
        backend,
    )
}

/// `payments/payments-gateway-db` on the given context.
pub(super) fn secret_ref(context: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(context),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Secret,
        name: "payments-gateway-db".to_owned(),
    }
}

/// The value the secret tests script for `password`: obviously fictional, and distinctive so a
/// test can look for it in text that must not hold it.
pub(super) const SENTINEL: &str = "FICTIONAL-sentinel-7731-NOT-A-REAL-SECRET";

/// Two contexts (`staging-eu`, `prod-payments`) holding the mock's three secrets; reveals end as
/// `reveal` says.
pub(super) fn api_with_secrets(reveal: &RevealBehavior) -> (Api, Arc<Spy>) {
    let scenario = || Scenario {
        secrets: vec![Step::Rows(
            fixture_backend::demo_secrets(),
            ResultScope::Complete,
        )],
        secret_values: BTreeMap::from([(
            (
                "payments".to_owned(),
                "payments-gateway-db".to_owned(),
                "password".to_owned(),
            ),
            SENTINEL.as_bytes().to_vec(),
        )]),
        reveal: reveal.clone(),
        ..Scenario::default()
    };
    let backend = Arc::new(Spy {
        inner: FixtureBackend::new(vec![
            (
                fixture_backend::context_info("staging-eu", "kubeconfig", true),
                scenario(),
            ),
            (
                fixture_backend::context_info("prod-payments", "kubeconfig", false),
                scenario(),
            ),
        ]),
        executes: AtomicUsize::new(0),
        reveals: AtomicUsize::new(0),
        versions: Mutex::new(Vec::new()),
        log_future_dropped: Arc::new(AtomicBool::new(false)),
        live_pods: Arc::default(),
        wave5: Wave5Calls::default(),
        yaml_reads: AtomicUsize::new(0),
    });
    (
        api_over(Arc::clone(&backend) as Arc<dyn ClusterBackend>),
        backend,
    )
}

/// An `Api` over `inner` with a spy in between, for the Wave 5 tests: it counts the dry runs,
/// replaces, execs, real pod creates and deletes the gate let through.
pub(super) fn api_over_fixture(inner: FixtureBackend) -> (Api, Arc<Spy>) {
    let backend = Arc::new(Spy {
        inner,
        executes: AtomicUsize::new(0),
        reveals: AtomicUsize::new(0),
        versions: Mutex::new(Vec::new()),
        log_future_dropped: Arc::new(AtomicBool::new(false)),
        live_pods: Arc::default(),
        wave5: Wave5Calls::default(),
        yaml_reads: AtomicUsize::new(0),
    });
    (
        api_over(Arc::clone(&backend) as Arc<dyn ClusterBackend>),
        backend,
    )
}

/// `payments/payments-gateway` Deployment on `staging-eu`, the mock's Edit YAML object.
pub(super) fn gateway_ref() -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Deployment,
        name: "payments-gateway".to_owned(),
    }
}
