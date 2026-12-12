//! The fixture's Wave 24 answers: deletes and workload changes, a workload's pods and logs, pod
//! usage, files in containers and debug containers. Fictional (rule E7); nothing here claims to
//! be observed cluster behaviour. What the user changed is recorded, so a test can check it; the
//! scripted lists do not change.

use super::{ActionBehavior, FIXTURE_RESOURCE_VERSION, LogStep, Scenario, Step, fixture_epoch};
use crate::ops::{DebugRequest, DebugStart, ExecEnd, ExecPipe, OpPreview, PodContainer, PodNow};
use crate::workload_logs::LogPod;
use kubecortex_core::{
    ActionOutcome, ContainerState, DryRun, GatedPatchTarget, ObjectFacts, ObjectOp, ObjectRef,
    PodRow, PodUsage, QueryError, QueryErrorKind, QueryResult, ResourceKind, Target,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// `(namespace, pod)`.
type PodKey = (String, String);
/// `(namespace, pod, container)`.
type ContainerKey = (String, String, String);

/// What `tar` finds in a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileScript {
    /// Files by full path. `tar -c` sends those below the path asked for.
    Files(Vec<(String, Vec<u8>)>),
    /// Exactly these bytes, whatever was asked, and this end: for an archive a hostile or broken
    /// container sends.
    Sends {
        /// What `tar` writes to its output.
        stdout: Vec<u8>,
        /// What it writes to its error output.
        stderr: String,
        /// How it ends.
        end: ExecEnd,
    },
    /// The image has no `tar`.
    NoTar,
}

/// What one context answers to the Wave 24 features.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpScenario {
    /// What reading an object before a change finds, by `(kind, name)`. Nothing by default.
    pub facts: BTreeMap<(String, String), ObjectFacts>,
    /// Pod use from the metrics server, as millicores and bytes, besides the Prometheus script's.
    pub usage: BTreeMap<PodKey, (u64, u64)>,
    /// A container's own log script, where it differs from its pod's.
    pub container_logs: BTreeMap<ContainerKey, Vec<LogStep>>,
    /// The files of a container. A container without a script has none, but has `tar`.
    pub files: BTreeMap<ContainerKey, FileScript>,
    /// Images no node can pull.
    pub missing_images: Vec<String>,
}

/// A copy into a container that the fixture took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The container, as `namespace/pod/container`.
    pub container: String,
    /// The folder `tar` was told to write in.
    pub into: String,
    /// The archive as it arrived.
    pub archive: Vec<u8>,
}

#[derive(Debug, Default)]
struct Log {
    changes: Vec<(ObjectOp, GatedPatchTarget)>,
    debug: Vec<(ObjectRef, String, String)>,
    received: Vec<Received>,
}

/// What the user changed, shared by clones of the backend.
#[derive(Debug, Clone, Default)]
pub(super) struct OpState(Arc<Mutex<Log>>);

impl OpState {
    fn lock(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `container` is a debug container the user added to `pod`.
    pub(super) fn is_debug(&self, pod: &ObjectRef, container: &str) -> bool {
        let log = self.lock();
        log.debug.iter().any(|(p, n, _)| p == pod && n == container)
    }
}

impl super::FixtureBackend {
    /// The deletes, scales and restarts this backend accepted through `Api::confirm_op`.
    pub fn object_ops(&self) -> Vec<(ObjectOp, GatedPatchTarget)> {
        self.ops.lock().changes.clone()
    }

    /// The files it was sent.
    pub fn received_files(&self) -> Vec<Received> {
        self.ops.lock().received.clone()
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu` changed by `edit`.
    ///
    /// [`FixtureBackend::demo`]: super::FixtureBackend::demo
    pub fn demo_with(edit: impl FnOnce(&mut Scenario)) -> Self {
        let mut contexts = super::demo::contexts(Duration::from_hours(1));
        let staging = contexts.iter_mut().find(|(i, _)| i.id.0 == "staging-eu");
        if let Some((_, scenario)) = staging {
            edit(scenario);
        }
        Self::new(contexts)
    }
}

/// The trait methods of the fixture backend, expanded inside `impl ClusterBackend for
/// FixtureBackend` so `fixture_backend.rs` gains one line.
macro_rules! op_fixture_methods {
    () => {
        fn prepare_object_op(
            &self,
            op: kubecortex_core::ObjectOp,
            target: &kubecortex_core::GatedPatchTarget,
        ) -> BoxFuture<Result<crate::ops::OpPreview, QueryError>> {
            let result = ops::prepare(self.scenario(&target.context), op, target);
            Box::pin(async move { result.map_err(|e| *e) })
        }

        fn execute_object_op(
            &self,
            op: kubecortex_core::ObjectOp,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
        ) -> BoxFuture<ActionOutcome> {
            let scenario = self.scenario(&target.context);
            let outcome = ops::execute(scenario, &self.ops, op, target, resource_version);
            Box::pin(async move { outcome })
        }

        fn workload_log_pods(
            &self,
            workload: &ObjectRef,
        ) -> BoxFuture<Result<Vec<crate::workload_logs::LogPod>, QueryError>> {
            let result = self
                .scenario_for(workload)
                .map(|s| ops::log_pods(s, workload))
                .map_err(|e| *e);
            Box::pin(async move { result })
        }

        fn pods_usage(
            &self,
            context: &ContextId,
            scope: kubecortex_core::ReadScope,
        ) -> BoxFuture<QueryResult<Vec<kubecortex_core::PodUsage>>> {
            let namespace = crate::pods_usage::namespace_of(&scope);
            let result = match self.scenario(context) {
                Some(scenario) => ops::usage(scenario, context, namespace),
                None => {
                    let target = target(context, namespace.map(str::to_owned), "PodMetrics");
                    QueryResult::Error(unknown_context_error(target))
                }
            };
            Box::pin(async move { result })
        }

        fn pod_now(&self, pod: &ObjectRef) -> BoxFuture<Result<crate::ops::PodNow, QueryError>> {
            let result = self
                .scenario_for(pod)
                .and_then(|s| ops::pod_now(s, &self.ops, pod))
                .map_err(|e| *e);
            Box::pin(async move { result })
        }

        fn exec_pipe(
            &self,
            pod: &ObjectRef,
            container: &str,
            argv: Vec<String>,
            _stdin: bool,
        ) -> BoxFuture<Result<crate::ops::ExecPipe, QueryError>> {
            let script = self
                .scenario_for(pod)
                .and_then(|s| ops::files(s, pod, container))
                .map_err(|e| *e);
            let (state, pod, container) = (self.ops.clone(), pod.clone(), container.to_owned());
            Box::pin(async move { Ok(ops::run_tar(script?, state, &pod, &container, &argv)) })
        }

        fn add_debug_container(
            &self,
            request: &crate::ops::DebugRequest,
            name: &str,
            resource_version: &str,
            dry_run: bool,
        ) -> BoxFuture<ActionOutcome> {
            let outcome = match self.scenario_for(&request.pod) {
                Ok(s) => ops::add_debug(s, &self.ops, request, name, resource_version, dry_run),
                Err(error) => ActionOutcome::Failed(*error),
            };
            Box::pin(async move { outcome })
        }

        fn debug_started(
            &self,
            pod: &ObjectRef,
            container: &str,
        ) -> BoxFuture<crate::ops::DebugStart> {
            let start = ops::started(self.scenario(&pod.context), &self.ops, pod, container);
            Box::pin(async move { start })
        }
    };
}

fn error(shown: &Target, kind: QueryErrorKind, message: impl Into<String>) -> QueryError {
    QueryError {
        kind,
        target: shown.clone(),
        message: message.into(),
    }
}

/// The scripted answer to a change: what the server would say to it, dry run or real.
pub(super) fn scripted_answer(
    behavior: &ActionBehavior,
    shown: &Target,
    version: &str,
    name: &str,
) -> Option<ActionOutcome> {
    let moved = || ActionOutcome::Conflict {
        confirmed_version: version.to_owned(),
        message: format!("{name} changed after you opened this confirmation, so nothing was done."),
    };
    match behavior {
        ActionBehavior::Reject(kind, message) => {
            Some(ActionOutcome::Failed(error(shown, *kind, message)))
        }
        ActionBehavior::Conflict => Some(moved()),
        ActionBehavior::Accept | ActionBehavior::NoDryRun(_) => {
            (version != FIXTURE_RESOURCE_VERSION).then(moved)
        }
    }
}

pub(super) fn scripted_dry_run(scenario: &Scenario, shown: &Target, accepted: &str) -> DryRun {
    match &scenario.actions {
        ActionBehavior::Accept | ActionBehavior::Conflict => DryRun::Accepted {
            summary: accepted.to_owned(),
        },
        ActionBehavior::Reject(kind, message) => DryRun::Rejected(error(shown, *kind, message)),
        ActionBehavior::NoDryRun(reason) => DryRun::NotOffered {
            reason: reason.clone(),
        },
    }
}

pub(super) fn prepare(
    scenario: Option<&Scenario>,
    op: ObjectOp,
    target: &GatedPatchTarget,
) -> Result<OpPreview, Box<QueryError>> {
    let shown = crate::merge_patch::target_of_patch(target);
    let Some(scenario) = scenario else {
        return Err(Box::new(super::unknown_context_error(shown)));
    };
    let accepted = match op {
        ObjectOp::Delete => "the server accepts the delete",
        ObjectOp::Scale { .. } | ObjectOp::Restart => "the server accepts the change",
    };
    let facts = scenario
        .ops
        .facts
        .get(&(target.kind.clone(), target.name.clone()));
    Ok(OpPreview {
        resource_version: FIXTURE_RESOURCE_VERSION.to_owned(),
        facts: facts.cloned().unwrap_or_default(),
        dry_run: scripted_dry_run(scenario, &shown, accepted),
    })
}

pub(super) fn execute(
    scenario: Option<&Scenario>,
    state: &OpState,
    op: ObjectOp,
    target: &GatedPatchTarget,
    version: &str,
) -> ActionOutcome {
    let shown = crate::merge_patch::target_of_patch(target);
    let Some(scenario) = scenario else {
        return ActionOutcome::Failed(super::unknown_context_error(shown));
    };
    if let Some(refused) = scripted_answer(&scenario.actions, &shown, version, &target.name) {
        return refused;
    }
    state.lock().changes.push((op, target.clone()));
    let (kind, name) = (&target.kind, &target.name);
    let left = scenario.ops.facts.get(&(kind.clone(), name.clone()));
    let left = left.map_or_default(|f| f.finalizers.clone());
    match op {
        ObjectOp::Delete if !left.is_empty() => ActionOutcome::Partial {
            done: format!("The server accepted the delete. {name} stays as Terminating until:"),
            remaining: left.iter().map(|f| format!("{f} is removed")).collect(),
        },
        ObjectOp::Delete => ActionOutcome::Done {
            summary: format!("{kind} {name} was deleted"),
        },
        ObjectOp::Scale { replicas } => ActionOutcome::Done {
            summary: format!("{kind} {name} was scaled to {replicas} replicas"),
        },
        ObjectOp::Restart => ActionOutcome::Done {
            summary: format!("{kind} {name} is restarting"),
        },
    }
}

/// The rows of the Pods script's first full list.
fn rows(scenario: &Scenario) -> &[PodRow] {
    scenario
        .pods
        .iter()
        .find_map(|step| match step {
            Step::Rows(rows, _) => Some(rows.as_slice()),
            Step::Dropped
            | Step::Failed(..)
            | Step::Unsupported(_)
            | Step::Wait(_)
            | Step::Until(_)
            | Step::Hang => None,
        })
        .unwrap_or_default()
}

fn containers(scenario: &Scenario, row: &PodRow) -> Vec<PodContainer> {
    let key = (row.namespace.clone(), row.name.clone());
    if let Some(detail) = scenario.pod_details.get(&key) {
        return detail
            .containers
            .iter()
            .map(|c| PodContainer {
                name: c.name.clone(),
                running: matches!(c.state, ContainerState::Running { .. }),
            })
            .collect();
    }
    // Fictional names for a pod whose detail is not scripted.
    ["api", "proxy"]
        .iter()
        .take(usize::try_from(row.ready.total).unwrap_or(0))
        .map(|name| PodContainer {
            name: (*name).to_owned(),
            running: row.ready.ready > 0,
        })
        .collect()
}

/// The fixture has no owner chain for every pod: a workload's are those named after it.
pub(super) fn log_pods(scenario: &Scenario, workload: &ObjectRef) -> Vec<LogPod> {
    let prefix = format!("{}-", workload.name);
    rows(scenario)
        .iter()
        .filter(|p| Some(&p.namespace) == workload.namespace.as_ref())
        .filter(|p| p.name.starts_with(&prefix))
        .map(|p| LogPod {
            name: p.name.clone(),
            created: p.created,
            containers: containers(scenario, p),
        })
        .collect()
}

pub(super) fn usage(
    scenario: &Scenario,
    context: &kubecortex_core::ContextId,
    namespace: Option<&str>,
) -> QueryResult<Vec<PodUsage>> {
    if scenario.metrics.is_none() {
        return QueryResult::Unsupported {
            reason: "no metrics server".to_owned(),
        };
    }
    let at = fixture_epoch();
    let scripted = scenario.prometheus.iter().flat_map(|p| &p.usage);
    let all: BTreeMap<_, _> = scripted.chain(&scenario.ops.usage).collect();
    let usage = all
        .into_iter()
        .filter(|((ns, _), _)| namespace.is_none_or(|only| only == ns))
        .map(|((ns, name), (cpu_millis, memory_bytes))| PodUsage {
            pod: ObjectRef {
                context: context.clone(),
                namespace: Some(ns.clone()),
                kind: ResourceKind::Pod,
                name: name.clone(),
            },
            cpu_millis: *cpu_millis,
            memory_bytes: *memory_bytes,
            at: at.checked_sub(Duration::from_secs(20)).unwrap_or(at),
        });
    super::io::snapshot(usage.collect())
}

pub(super) fn pod_now(
    scenario: &Scenario,
    state: &OpState,
    pod: &ObjectRef,
) -> Result<PodNow, Box<QueryError>> {
    let found = rows(scenario)
        .iter()
        .find(|p| Some(&p.namespace) == pod.namespace.as_ref() && p.name == pod.name);
    let Some(row) = found else {
        let shown = crate::actions::target_of(pod);
        let text = format!("no pod {} in the fixture", pod.name);
        return Err(Box::new(error(&shown, QueryErrorKind::Other, text)));
    };
    let log = state.lock();
    let added = log.debug.iter().filter(|(p, _, _)| p == pod);
    Ok(PodNow {
        uid: format!("uid-{}", pod.name),
        resource_version: FIXTURE_RESOURCE_VERSION.to_owned(),
        containers: containers(scenario, row),
        debug_containers: added.map(|(_, name, _)| name.clone()).collect(),
    })
}

pub(super) fn add_debug(
    scenario: &Scenario,
    state: &OpState,
    request: &DebugRequest,
    name: &str,
    version: &str,
    dry: bool,
) -> ActionOutcome {
    let shown = crate::actions::target_of(&request.pod);
    // A conflict is only met by the real call: the dry run ran at the version just read.
    let only_later = dry && scenario.actions == ActionBehavior::Conflict;
    if !only_later && let Some(refused) = scripted_answer(&scenario.actions, &shown, version, name)
    {
        return refused;
    }
    if dry {
        return ActionOutcome::Done {
            summary: "the server accepts the container".to_owned(),
        };
    }
    let added = (request.pod.clone(), name.to_owned(), request.image.clone());
    state.lock().debug.push(added);
    ActionOutcome::Done {
        summary: format!("Debug container {name} was added to {}", request.pod.name),
    }
}

pub(super) fn started(
    scenario: Option<&Scenario>,
    state: &OpState,
    pod: &ObjectRef,
    container: &str,
) -> DebugStart {
    let log = state.lock();
    let image = log
        .debug
        .iter()
        .find(|(p, name, _)| p == pod && name == container)
        .map(|(_, _, image)| image);
    match (image, scenario) {
        (Some(image), Some(s)) if s.ops.missing_images.contains(image) => {
            DebugStart::CannotPull("ImagePullBackOff".to_owned())
        }
        (Some(_), Some(_)) => DebugStart::Running,
        (None, _) | (_, None) => DebugStart::Failed("the pod has no such container".to_owned()),
    }
}

/// The file script of a container, or the refusal of every command in this context's pods.
pub(super) fn files(
    scenario: &Scenario,
    pod: &ObjectRef,
    container: &str,
) -> Result<FileScript, Box<QueryError>> {
    if let ActionBehavior::Reject(kind, message) = &scenario.actions {
        let shown = crate::actions::target_of(pod);
        return Err(Box::new(error(&shown, *kind, message)));
    }
    let namespace = pod.namespace.clone().unwrap_or_default();
    let key = (namespace, pod.name.clone(), container.to_owned());
    let script = scenario.ops.files.get(&key).cloned();
    Ok(script.unwrap_or_else(|| FileScript::Files(Vec::new())))
}

/// The archive `tar -cf - -C folder ./name` writes, or `None` when nothing is there.
fn archive(files: &[(String, Vec<u8>)], folder: &str, name: &str) -> Option<Vec<u8>> {
    let asked = format!("{}/{name}", folder.trim_end_matches('/'));
    let mut builder = tar::Builder::new(Vec::new());
    let mut any = false;
    for (path, contents) in files {
        let below = path.strip_prefix(&asked);
        if !below.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
            continue;
        }
        any = true;
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(contents.len()).unwrap_or(u64::MAX));
        header.set_mode(0o644);
        let inside = format!("./{name}{}", below.unwrap_or_default());
        builder
            .append_data(&mut header, inside, contents.as_slice())
            .ok()?;
    }
    if any { builder.into_inner().ok() } else { None }
}

/// Plays `tar` in a container. Other commands answer like `tar --help`: they run and say nothing.
pub(super) fn run_tar(
    script: FileScript,
    state: OpState,
    pod: &ObjectRef,
    container: &str,
    argv: &[String],
) -> ExecPipe {
    let (mut out, stdout) = tokio::io::duplex(64 * 1024);
    let (mut err, stderr) = tokio::io::duplex(64 * 1024);
    let (stdin, mut input) = tokio::io::duplex(64 * 1024);
    let (tell, told) = tokio::sync::oneshot::channel();
    let arg = |at: usize| argv.get(at).cloned().unwrap_or_default();
    let (mode, folder) = (arg(1), arg(4));
    let name = arg(5).trim_start_matches("./").to_owned();
    let container = format!(
        "{}/{}/{container}",
        pod.namespace.clone().unwrap_or_default(),
        pod.name
    );
    let task = tokio::spawn(async move {
        let (bytes, said, end) = match script {
            FileScript::NoTar => {
                let text = "exec: \"tar\": executable file not found in $PATH".to_owned();
                (Vec::new(), String::new(), ExecEnd::NotStarted(text))
            }
            FileScript::Sends {
                stdout,
                stderr,
                end,
            } if mode == "-cf" => (stdout, stderr, end),
            FileScript::Files(files) if mode == "-cf" => match archive(&files, &folder, &name) {
                Some(bytes) => (bytes, String::new(), ExecEnd::Exited(0)),
                None => (
                    Vec::new(),
                    format!("tar: ./{name}: Cannot stat: No such file or directory\n"),
                    ExecEnd::Exited(2),
                ),
            },
            FileScript::Files(_) | FileScript::Sends { .. } => {
                if mode.starts_with("-x") {
                    let mut archive = Vec::new();
                    let _all = input.read_to_end(&mut archive).await;
                    state.lock().received.push(Received {
                        container,
                        into: folder,
                        archive,
                    });
                }
                (Vec::new(), String::new(), ExecEnd::Exited(0))
            }
        };
        // A reader that went away is the caller's to notice.
        let _sent = out.write_all(&bytes).await;
        let _said = err.write_all(said.as_bytes()).await;
        let _told = tell.send(end);
    });
    ExecPipe {
        stdout: Box::new(stdout),
        stderr: Box::new(stderr),
        stdin: Some(Box::new(stdin)),
        end: Box::pin(async move { told.await.unwrap_or(ExecEnd::Lost) }),
        guard: Box::new(Connection(task)),
    }
}

/// Dropping it closes the connection, as a real one.
struct Connection(tokio::task::JoinHandle<()>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn line(text: &str) -> LogStep {
    LogStep::Line(text.to_owned())
}

/// The mock's Wave 24 data for `staging-eu` (`design/mock/index.html`).
pub(super) fn add_demo(scenario: &mut Scenario) {
    scenario.objects.insert(
        (
            ResourceKind::StatefulSet,
            Some("payments".to_owned()),
            "fraud-score".to_owned(),
        ),
        "apiVersion: apps/v1\nkind: StatefulSet\nmetadata:\n  name: fraud-score\n  namespace: \
         payments\nspec:\n  replicas: 2\n"
            .to_owned(),
    );
    let ops = &mut scenario.ops;
    let logs: [(&str, &str, Vec<LogStep>); 4] = [
        (
            "2xkqp",
            "api",
            vec![
                line(r#"{"level":"info","msg":"order accepted","order":7730,"ms":18}"#),
                line(
                    r#"{"level":"error","msg":"payment refused","order":7732,"code":"card_declined"}"#,
                ),
                line(r#"{"level":"info","msg":"order accepted","order":7733,"ms":21}"#),
            ],
        ),
        (
            "2xkqp",
            "proxy",
            vec![line("GET /healthz 200"), line("POST /api/checkout 202")],
        ),
        (
            "9wq4m",
            "api",
            vec![
                line(
                    r#"{"level":"warn","msg":"upstream slow","upstream":"payments-gateway","ms":2104}"#,
                ),
                line(
                    r#"{"level":"info","msg":"order queued","order":7731,"upstream":"payments-gateway","attempt":"1 of 3"}"#,
                ),
                line(r#"{"msg":"cut off in the mid"#),
            ],
        ),
        ("9wq4m", "proxy", vec![line("GET /healthz 200")]),
    ];
    for (pod, container, steps) in logs {
        let key = (
            "checkout".to_owned(),
            format!("checkout-api-7d9f8c6b5-{pod}"),
            container.to_owned(),
        );
        ops.container_logs.insert(key, steps);
    }
    let mib = 1 << 20;
    for (ns, pod, cpu, memory) in [
        ("checkout", "checkout-api-7d9f8c6b5-9wq4m", 128, 402 * mib),
        ("checkout", "cart-worker-5c8b7f9d4-hh2lz", 12, 88 * mib),
        ("ingress", "edge-proxy-6c9d8f7b4-4m2wx", 61, 143 * mib),
    ] {
        ops.usage
            .insert((ns.to_owned(), pod.to_owned()), (cpu, memory));
    }
    let api = (
        "checkout".to_owned(),
        "checkout-api-7d9f8c6b5-2xkqp".to_owned(),
    );
    let file = |path: &str, text: &str| (path.to_owned(), text.as_bytes().to_vec());
    ops.files.insert(
        (api.0.clone(), api.1.clone(), "api".to_owned()),
        FileScript::Files(vec![
            file("/var/log/checkout/access.log", "GET /healthz 200\n"),
            file("/var/log/checkout/2026-12-05/orders.log", "order 7731\n"),
            file("/app/settings.json", "{\"region\":\"eu\"}\n"),
        ]),
    );
    ops.files
        .insert((api.0, api.1, "proxy".to_owned()), FileScript::NoTar);
}
