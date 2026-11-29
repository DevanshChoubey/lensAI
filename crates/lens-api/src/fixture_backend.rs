//! A [`ClusterBackend`] that replays fictional scenarios, so the app's UI tests and its `--demo`
//! mode can show every state (live, stale, partial, forbidden, signed out) without a cluster
//! (rules C3, E1, E4).
//!
//! Everything here is invented (rule E7): `example.com` servers, made-up names. Nothing in a
//! scenario claims to be observed cluster behaviour. Row times are fixed offsets from
//! [`fixture_epoch`], so no wall clock is read (rule E4).

use crate::actions::target_of;
use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::logs::{LogRequest, LogSink};
use lens_core::{
    Action, ActionOutcome, ContextId, ContextInfo, DeploymentRow, DryRun, EventRow, NamespacePhase,
    NamespaceRow, NamespaceScope, NodeRow, ObjectRef, PodDetail, PodPhase, PodRow, QueryError,
    QueryErrorKind, QueryResult, ReadyCount, ResultScope, StreamState, Target,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod demo;
mod demo_detail;
mod demo_workloads;
mod io;

/// One scripted step of a watch. A watch runs its steps in order, then stays connected and silent
/// (it never ends by itself, so the last state stays as the script left it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<T> {
    /// The watch delivers this full list; it is live.
    Rows(Vec<T>, ResultScope),
    /// The watch loses its connection; a live value turns stale.
    Dropped,
    /// The watch fails with this kind and message.
    Failed(QueryErrorKind, String),
    /// The backend does not handle the request; the string says why.
    Unsupported(String),
    /// Pause for this long (tokio time, on `lens-api`'s runtime).
    Wait(Duration),
    /// Stop here; later steps never run.
    Hang,
}

/// One scripted step of a log stream. After the last step the stream stays open and silent,
/// unless a step ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStep {
    /// One line of text. The sink strips control characters, as it does for a real backend.
    Line(String),
    /// This many generated lines (`burst line 1 of N` and so on), delivered without pausing, to
    /// overflow a small ring.
    Burst(u32),
    /// Pause for this long (tokio time, on `lens-api`'s runtime).
    Wait(Duration),
    /// The server ends the stream, as when the container exits.
    End,
    /// The stream fails with this kind and message.
    Fail(QueryErrorKind, String),
}

/// How a context answers actions on its pods.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActionBehavior {
    /// The dry run is accepted and the real call succeeds, provided it carries the resource
    /// version `prepare` returned ([`FIXTURE_RESOURCE_VERSION`]).
    #[default]
    Accept,
    /// The dry run is rejected with this kind and message, and so would the real call be.
    Reject(QueryErrorKind, String),
    /// The dry run is accepted, but the real call finds the object changed: a conflict.
    Conflict,
    /// There is no dry run, for this reason; the real call succeeds.
    NoDryRun(String),
}

/// The resource version every fixture pod has when `prepare` reads it.
pub const FIXTURE_RESOURCE_VERSION: &str = "4821";

/// What one context shows: a script per watch and per read. Keys of the maps are
/// `(namespace, pod name)`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scenario {
    /// The script for the Namespaces watch.
    pub namespaces: Vec<Step<NamespaceRow>>,
    /// The script for the Pods watch. `NamespaceScope::One` keeps only that namespace's rows.
    pub pods: Vec<Step<PodRow>>,
    /// What `get_pod` returns per pod. A pod without an entry is reported as unsupported.
    pub pod_details: BTreeMap<(String, String), PodDetail>,
    /// What `get_yaml` returns per pod. A pod without an entry is reported as unsupported.
    pub yaml: BTreeMap<(String, String), String>,
    /// The script for the Deployments watch. `NamespaceScope::One` keeps only that namespace's
    /// rows.
    pub deployments: Vec<Step<DeploymentRow>>,
    /// The script for the Nodes watch.
    pub nodes: Vec<Step<NodeRow>>,
    /// Pods a `PodDisruptionBudget` blocks from eviction, per node name, as `namespace/pod`. A
    /// drain of that node previews them as blocked and ends as `ActionOutcome::Partial`.
    pub drain_blocked: BTreeMap<String, Vec<String>>,
    /// The script for the Events watch. `scope` and `involved` filter the delivered rows.
    pub events: Vec<Step<EventRow>>,
    /// The log script per pod. The same script serves the previous container instance and
    /// ignores `tail_lines`: fixtures do not model them. A pod without a script fails.
    pub logs: BTreeMap<(String, String), Vec<LogStep>>,
    /// How actions on this context's pods end.
    pub actions: ActionBehavior,
}

/// The fixed instant row ages are measured back from. Far from zero so every age subtracts.
pub fn fixture_epoch() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// A backend replaying fictional [`Scenario`]s, one per context.
#[derive(Debug, Clone)]
pub struct FixtureBackend {
    contexts: Vec<(ContextInfo, Scenario)>,
}

impl FixtureBackend {
    /// A backend serving exactly these contexts, in this order. Any other context fails with
    /// [`QueryErrorKind::BadKubeconfig`].
    pub fn new(contexts: Vec<(ContextInfo, Scenario)>) -> Self {
        Self { contexts }
    }

    /// The four mock contexts: `kind-dev` live, `staging-eu` live with failing pods and then
    /// dropped after 20 seconds, `prod-payments` partial, `edge-lab` signed out.
    pub fn demo() -> Self {
        Self::demo_dropping_after(Duration::from_secs(20))
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu` dropping after `drop_after` (tests pass a
    /// short pause).
    pub fn demo_dropping_after(drop_after: Duration) -> Self {
        Self::new(demo::contexts(drop_after))
    }

    fn scenario_for(&self, target: &ObjectRef) -> Result<&Scenario, Box<QueryError>> {
        self.scenario(&target.context)
            .ok_or_else(|| Box::new(unknown_context_error(target_of(target))))
    }

    fn scenario(&self, context: &ContextId) -> Option<&Scenario> {
        self.contexts
            .iter()
            .find(|(info, _)| &info.id == context)
            .map(|(_, scenario)| scenario)
    }
}

impl ClusterBackend for FixtureBackend {
    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        Ok(self.contexts.iter().map(|(info, _)| info.clone()).collect())
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        let target = target(&context, None, "Namespace");
        match self.scenario(&context) {
            Some(scenario) => run(scenario.namespaces.clone(), target, sink, |rows| rows),
            None => unknown_context(target, sink),
        }
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            NamespaceScope::All => None,
            NamespaceScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace.clone(), "Pod");
        match self.scenario(&context) {
            Some(scenario) => run(
                scenario.pods.clone(),
                target,
                sink,
                move |rows| match &namespace {
                    None => rows,
                    Some(ns) => rows.into_iter().filter(|p| &p.namespace == ns).collect(),
                },
            ),
            None => unknown_context(target, sink),
        }
    }

    fn watch_deployments(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            NamespaceScope::All => None,
            NamespaceScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace.clone(), "Deployment");
        match self.scenario(&context) {
            Some(scenario) => {
                run(
                    scenario.deployments.clone(),
                    target,
                    sink,
                    move |rows| match &namespace {
                        None => rows,
                        Some(ns) => rows.into_iter().filter(|d| &d.namespace == ns).collect(),
                    },
                )
            }
            None => unknown_context(target, sink),
        }
    }

    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        let target = target(&context, None, "Node");
        match self.scenario(&context) {
            Some(scenario) => run(scenario.nodes.clone(), target, sink, |rows| rows),
            None => unknown_context(target, sink),
        }
    }

    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io::prepare(scenario, *action, target),
            Err(error) => Err(error),
        }
        .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        let outcome = match self.scenario_for(target) {
            Ok(scenario) => io::execute(scenario, *action, target, resource_version),
            Err(error) => ActionOutcome::Failed(*error),
        };
        Box::pin(async move { outcome })
    }

    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        let result = match self.scenario(context) {
            Some(scenario) => io::get_pod(scenario, context, namespace, name),
            None => QueryResult::Error(unknown_context_error(target(
                context,
                Some(namespace.to_owned()),
                "Pod",
            ))),
        };
        Box::pin(async move { result })
    }

    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        let result = match self.scenario(&target.context) {
            Some(scenario) => io::get_yaml(scenario, target),
            None => QueryResult::Error(unknown_context_error(target_of(target))),
        };
        Box::pin(async move { result })
    }

    fn watch_events(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            NamespaceScope::All => None,
            NamespaceScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace, "Event");
        match self.scenario(&context) {
            Some(scenario) => run(scenario.events.clone(), target, sink, move |rows| {
                io::select_events(rows, &scope, involved.as_ref())
            }),
            None => unknown_context(target, sink),
        }
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        let target = Target {
            context: request.context.clone(),
            namespace: Some(request.namespace.clone()),
            kind: "Pod".to_owned(),
            name: Some(request.pod.clone()),
        };
        if let Some(scenario) = self.scenario(&request.context) {
            io::stream_logs(scenario, &request, target, sink)
        } else {
            sink.state(StreamState::Failed(unknown_context_error(target)));
            Box::pin(async {})
        }
    }
}

fn target(context: &ContextId, namespace: Option<String>, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace,
        kind: kind.to_owned(),
        name: None,
    }
}

fn unknown_context_error(target: Target) -> QueryError {
    QueryError {
        kind: QueryErrorKind::BadKubeconfig,
        message: format!(
            "no context named {} in the fixture scenarios",
            target.context
        ),
        target,
    }
}

fn unknown_context<T: Send + Sync + 'static>(target: Target, sink: WatchSink<T>) -> BoxFuture {
    Box::pin(async move {
        sink.failed(unknown_context_error(target));
        std::future::pending::<()>().await;
    })
}

/// Replays `steps` into `sink`, passing delivered rows through `select`, then stays silent.
fn run<T: Clone + Send + Sync + 'static>(
    steps: Vec<Step<T>>,
    target: Target,
    sink: WatchSink<T>,
    select: impl Fn(Vec<T>) -> Vec<T> + Send + 'static,
) -> BoxFuture {
    Box::pin(async move {
        for step in steps {
            match step {
                Step::Rows(rows, scope) => sink.rows(select(rows), scope),
                Step::Dropped => sink.dropped(),
                Step::Failed(kind, message) => sink.failed(QueryError {
                    kind,
                    target: target.clone(),
                    message,
                }),
                Step::Unsupported(reason) => sink.unsupported(reason),
                Step::Wait(pause) => tokio::time::sleep(pause).await,
                Step::Hang => break,
            }
        }
        // Ending the future would make the Api mark the value stale; a script only drops when
        // it says `Dropped`.
        std::future::pending::<()>().await;
    })
}

/// A fictional kubeconfig context for a scenario.
pub(crate) fn context_info(name: &str, source: &str, is_current: bool) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: format!("https://{name}.example.com:6443"),
        user: format!("{name}-user"),
        namespace: None,
        source: PathBuf::from(source),
        is_current,
    }
}

pub(crate) use demo_workloads::{deployments as demo_deployments, nodes as demo_nodes};

/// An Active namespace created `age` before [`fixture_epoch`].
pub(crate) fn namespace(name: &str, age: Duration) -> NamespaceRow {
    NamespaceRow {
        name: name.to_owned(),
        phase: NamespacePhase::Active,
        created: fixture_epoch().checked_sub(age),
    }
}

/// A pod as `kubectl get pods` would list it: `status` is the STATUS word, `ready` is
/// ready/total containers.
pub(crate) fn pod(
    namespace: &str,
    name: &str,
    status: &str,
    ready: (u32, u32),
    restarts: u32,
    node: Option<&str>,
    age: Duration,
) -> PodRow {
    let phase = match status {
        "Running" | "CrashLoopBackOff" => PodPhase::Running,
        "Pending" | "ImagePullBackOff" => PodPhase::Pending,
        "Completed" => PodPhase::Succeeded,
        other => PodPhase::Other(other.to_owned()),
    };
    PodRow {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        phase,
        status: status.to_owned(),
        ready: ReadyCount {
            ready: ready.0,
            total: ready.1,
        },
        restarts,
        node: node.map(str::to_owned),
        created: fixture_epoch().checked_sub(age),
    }
}

#[cfg(test)]
mod tests;
