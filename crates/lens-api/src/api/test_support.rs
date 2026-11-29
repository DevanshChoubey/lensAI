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
use lens_core::{
    Action, ActionOutcome, ContextId, ContextInfo, DeploymentRow, DryRun, EventRow, NamespaceRow,
    NamespaceScope, NodeRow, ObjectRef, PodDetail, PodRow, QueryError, QueryResult, ResourceKind,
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
}

impl ClusterBackend for Spy {
    crate::delegate_wave4_reads!(self, inner);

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
    ) -> BoxFuture<Result<lens_core::SecretValue, QueryError>> {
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
        scope: NamespaceScope,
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
        self.inner.get_yaml(target)
    }

    fn watch_events(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        self.inner.watch_events(context, scope, involved, sink)
    }

    fn watch_deployments(
        &self,
        context: ContextId,
        scope: NamespaceScope,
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
    });
    (
        api_over(Arc::clone(&backend) as Arc<dyn ClusterBackend>),
        backend,
    )
}
