//! The real reads behind the assistant's tools (Wave 7, task A7). Each one calls the same
//! [`ClusterBackend`] read a screen calls (rule C5), waits for one answer, and turns the typed
//! result into lines with `reads_rows`. Nothing here can reach a Secret value, Helm values, a
//! manifest, terminal text or an environment value: the rows have no such fields (rule D7).
//!
//! Cancellation (rule D4): a read is a future inside the turn's task. Aborting the task drops it,
//! and with it the watch or request it holds. A list that arrives through a watch is read once and
//! the watch is dropped, so its value is a snapshot taken now, never "live" (rule A2).

use super::reads_rows::{
    config_keys, deployment_lines, detail_lines, diff_lines, event_lines, kind_row_lines,
    node_lines, pod_detail_lines, pod_lines, problem_lines, release_lines, secret_keys,
    topology_lines,
};
use super::tools::{ReadArgs, ReadTool};
use super::turn::{ReadOutput, ReadSource};
use super::view::{LogView, ReadResult};
use crate::api::{ProblemResults, problems_of};
use crate::backend::{BoxFuture, ClusterBackend, Repaint, Slot, WatchSink};
use crate::topology_view;
use lensai_core::{
    Clock, ContextId, Freshness, KindList, NamespaceScope, ObjectRef, QueryError, QueryResult,
    ReleaseRef, ResourceKind, ResultScope, Snapshot, SourceTarget,
};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// How long a read waits for the first answer of a watch before it says so.
const FIRST_ANSWER: Duration = Duration::from_secs(15);
/// How often a waiting read looks at its watch.
const LOOK_EVERY: Duration = Duration::from_millis(5);
/// How a read that the backend does not support starts its reason, so the MCP server can keep it
/// `Unsupported` (rule A1).
pub(crate) const UNSUPPORTED: &str = "not supported: ";
/// How many log lines a read asks for (Wave 7 O5).
pub(crate) const LOG_LINES: u32 = 200;

/// What the reads need from `Api`, bound when the assistant is attached to it.
#[derive(Clone)]
pub(crate) struct ReadDeps {
    pub backend: Arc<dyn ClusterBackend>,
    pub clock: Arc<dyn Clock>,
}

/// The reads over the app's backend. Unbound until [`ReadSource::bind`] gives it the backend.
#[derive(Default)]
pub(crate) struct LiveReads {
    deps: OnceLock<ReadDeps>,
}

impl ReadSource for LiveReads {
    fn bind(&self, deps: ReadDeps) {
        // A second bind keeps the first: the reads of one `Api` never change backend.
        let _kept = self.deps.set(deps);
    }

    fn read(
        &self,
        tool: ReadTool,
        args: ReadArgs,
        context: ContextId,
    ) -> BoxFuture<Result<ReadOutput, String>> {
        let Some(deps) = self.deps.get().cloned() else {
            return Box::pin(async {
                Err("the assistant is not attached to a backend".to_owned())
            });
        };
        let ask = Ask {
            context,
            namespace: args.namespace.filter(|n| !n.is_empty()),
            name: args.name.filter(|n| !n.is_empty()),
        };
        // A hostile or malformed name is refused before any read: the cluster would answer with
        // an empty list, which the model would read as "nothing there" (rule A1).
        // The refusal is a read that says so in its body and is partial, so the model never
        // takes it for an empty list.
        if let Err(refusal) = ask.validate() {
            let at = deps.clock.now();
            let context = ask.context.clone();
            return Box::pin(async move {
                Ok(out(
                    rows_result("Read refused", vec![format!("Not read: {refusal}")]),
                    SourceTarget::Context(context),
                    "Read refused, nothing was read".to_owned(),
                    Freshness::Snapshot { at },
                    ResultScope::Partial {
                        missing: vec!["everything this read asked for".to_owned()],
                    },
                ))
            });
        }
        Box::pin(async move { run(&deps, tool, ask).await })
    }
}

/// What a read was asked, on the conversation's context.
struct Ask {
    context: ContextId,
    namespace: Option<String>,
    name: Option<String>,
}

/// Whether `text` is a DNS-1123 label: 1 to 63 of `a-z`, `0-9`, `-`, starting and ending with an
/// alphanumeric.
fn is_dns_label(text: &str) -> bool {
    is_dns_part(text, 63)
}

/// Whether `text` is a DNS-1123 subdomain: dot-separated labels, at most 253 bytes. Kubernetes
/// object names and Helm release names fit this.
fn is_dns_subdomain(text: &str) -> bool {
    text.len() <= 253 && text.split('.').all(|part| is_dns_part(part, 63))
}

fn is_dns_part(text: &str, max: usize) -> bool {
    let edge = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    !text.is_empty()
        && text.len() <= max
        && text.starts_with(edge)
        && text.ends_with(edge)
        && text.chars().all(|c| edge(c) || c == '-')
}

impl Ask {
    /// The reason to refuse when the namespace is not a DNS-1123 label or the name is not a DNS-1123
    /// subdomain. The refusal never repeats the argument.
    fn validate(&self) -> Result<(), String> {
        if self.namespace.as_deref().is_some_and(|n| !is_dns_label(n)) {
            return Err(
                "the namespace argument is not a valid Kubernetes namespace name (lowercase letters, digits and '-', at most 63 characters)"
                    .to_owned(),
            );
        }
        if self.name.as_deref().is_some_and(|n| !is_dns_subdomain(n)) {
            return Err(
                "the name argument is not a valid Kubernetes object name (lowercase letters, digits, '-' and '.', at most 253 characters)"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn scope(&self) -> NamespaceScope {
        self.namespace
            .clone()
            .map_or(NamespaceScope::All, NamespaceScope::One)
    }

    fn namespace(&self) -> Result<&str, String> {
        self.namespace
            .as_deref()
            .ok_or_else(|| "this read needs a namespace".to_owned())
    }

    fn name(&self) -> Result<&str, String> {
        self.name
            .as_deref()
            .ok_or_else(|| "this read needs a name".to_owned())
    }

    fn object(&self, kind: ResourceKind) -> Result<ObjectRef, String> {
        Ok(ObjectRef {
            context: self.context.clone(),
            namespace: Some(self.namespace()?.to_owned()),
            kind,
            name: self.name()?.to_owned(),
        })
    }

    fn release(&self) -> Result<ReleaseRef, String> {
        Ok(ReleaseRef {
            context: self.context.clone(),
            namespace: self.namespace()?.to_owned(),
            name: self.name()?.to_owned(),
        })
    }

    fn place(&self) -> String {
        self.namespace.as_ref().map_or_else(
            || "every namespace".to_owned(),
            |ns| format!("namespace {ns}"),
        )
    }

    fn in_namespace(&self) -> SourceTarget {
        SourceTarget::Namespace {
            context: self.context.clone(),
            namespace: self.namespace.clone(),
        }
    }
}

/// The reason a failed read gives the model and the screen: the kind of failure and what was
/// asked, in the engine's words. The server's message is not passed on: a Helm or API error can
/// quote text the cluster wrote (rule D7).
pub(crate) fn failure(error: &QueryError) -> String {
    format!("{} ({})", error.kind, error.target.kind)
}

/// A one-shot result settled as a snapshot taken now (rule A2).
pub(crate) fn settle<T>(result: QueryResult<T>, clock: &dyn Clock) -> Result<Snapshot<T>, String> {
    match result {
        QueryResult::Value(mut snapshot) => {
            snapshot.freshness = Freshness::Snapshot { at: clock.now() };
            Ok(snapshot)
        }
        QueryResult::Unsupported { reason } => Err(format!(
            "{UNSUPPORTED}{}",
            super::reads_rows::free_text(&reason)
        )),
        QueryResult::Error(error) => Err(failure(&error)),
    }
}

/// A watch's first list settled: live becomes a snapshot taken now (the watch is dropped right
/// after), stale and snapshot keep what they say.
pub(crate) fn settle_list<T>(
    result: QueryResult<Vec<T>>,
    clock: &dyn Clock,
) -> Result<Snapshot<Vec<T>>, String> {
    match result {
        QueryResult::Value(mut snapshot) => {
            if snapshot.freshness == Freshness::Live {
                snapshot.freshness = Freshness::Snapshot { at: clock.now() };
            }
            Ok(snapshot)
        }
        QueryResult::Unsupported { reason } => {
            settle::<Vec<T>>(QueryResult::Unsupported { reason }, clock)
        }
        QueryResult::Error(error) => settle::<Vec<T>>(QueryResult::Error(error), clock),
    }
}

/// Starts one watch, waits for its first result and drops it. A result that is already stale
/// when it is first looked at (the watch dropped at once) is returned as stale.
pub(crate) async fn first_result<T: Clone + Send + Sync + 'static>(
    deps: &ReadDeps,
    start: impl FnOnce(WatchSink<T>) -> BoxFuture,
) -> Result<QueryResult<Vec<T>>, String> {
    let slot = Slot::new();
    let repaint: Repaint = Arc::new(|| {});
    let sink = WatchSink::new(Arc::clone(&slot), Arc::clone(&deps.clock), repaint);
    let mut watch = start(sink.clone());
    let limit = tokio::time::sleep(FIRST_ANSWER);
    tokio::pin!(limit);
    loop {
        if let Some(latest) = slot.latest() {
            return Ok(latest.as_ref().clone());
        }
        tokio::select! {
            () = &mut watch => {
                sink.dropped();
                return slot.latest().map(|l| l.as_ref().clone()).ok_or_else(|| {
                    "the read ended before the cluster answered".to_owned()
                });
            }
            () = &mut limit => {
                return Err(format!("no answer in {} seconds", FIRST_ANSWER.as_secs()));
            }
            () = tokio::time::sleep(LOOK_EVERY) => {}
        }
    }
}

fn out(
    result: ReadResult,
    target: SourceTarget,
    label: String,
    freshness: Freshness,
    scope: ResultScope,
) -> ReadOutput {
    ReadOutput {
        result,
        target,
        label,
        freshness,
        scope,
        revision: None,
    }
}

fn rows_result(subject: &str, lines: Vec<String>) -> ReadResult {
    ReadResult::Rows {
        subject: subject.to_owned(),
        lines,
    }
}

async fn run(deps: &ReadDeps, tool: ReadTool, ask: Ask) -> Result<ReadOutput, String> {
    match tool {
        ReadTool::Pods => pods(deps, &ask).await,
        ReadTool::Pod => pod(deps, &ask).await,
        ReadTool::Workload => workload(deps, &ask).await,
        ReadTool::Nodes => nodes(deps, &ask).await,
        ReadTool::Events => events(deps, &ask).await,
        ReadTool::PodLogs => pod_logs(deps, &ask).await,
        ReadTool::HelmReleases => helm_releases(deps, &ask).await,
        ReadTool::HelmChanges => helm_changes(deps, &ask).await,
        ReadTool::NetworkPolicies => network_policies(deps, &ask).await,
        ReadTool::Topology => topology(deps, &ask).await,
        ReadTool::Problems => problems(deps, &ask).await,
        ReadTool::SecretKeys => secret_key_names(deps, &ask).await,
        ReadTool::ConfigKeys => config_key_names(deps, &ask).await,
    }
}

async fn pods(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let backend = Arc::clone(&deps.backend);
    let (ctx, scope) = (ask.context.clone(), ask.scope());
    let list = first_result(deps, move |sink| backend.watch_pods(ctx, scope, sink)).await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    let label = format!("Pods in {}", ask.place());
    Ok(out(
        rows_result(&label, pod_lines(&list.value, ask.name.as_deref())),
        ask.in_namespace(),
        label,
        list.freshness,
        list.scope,
    ))
}

async fn pod(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let target = ask.object(ResourceKind::Pod)?;
    let read = deps
        .backend
        .get_pod(&ask.context, ask.namespace()?, ask.name()?)
        .await;
    let detail = settle(read, deps.clock.as_ref())?;
    let label = format!("Pod {}", target.name);
    Ok(out(
        rows_result(&label, pod_detail_lines(&detail.value)),
        SourceTarget::Object(target),
        label,
        detail.freshness,
        detail.scope,
    ))
}

async fn workload(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let target = ask.object(ResourceKind::Deployment)?;
    let backend = Arc::clone(&deps.backend);
    let (ctx, scope) = (ask.context.clone(), ask.scope());
    let list = first_result(deps, move |sink| {
        backend.watch_deployments(ctx, scope, sink)
    })
    .await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    let lines = deployment_lines(&list.value, Some(&target.name));
    if lines.is_empty() {
        return Err(format!("no Deployment called {} was listed", target.name));
    }
    let label = format!("Deployment {}", target.name);
    Ok(out(
        rows_result(&label, lines),
        SourceTarget::Object(target),
        label,
        list.freshness,
        list.scope,
    ))
}

async fn nodes(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let backend = Arc::clone(&deps.backend);
    let ctx = ask.context.clone();
    let list = first_result(deps, move |sink| backend.watch_nodes(ctx, sink)).await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    Ok(out(
        rows_result("Nodes", node_lines(&list.value)),
        SourceTarget::Context(ask.context.clone()),
        "Nodes".to_owned(),
        list.freshness,
        list.scope,
    ))
}

async fn events(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let backend = Arc::clone(&deps.backend);
    let (ctx, scope) = (ask.context.clone(), ask.scope());
    let list = first_result(deps, move |sink| {
        backend.watch_events(ctx, scope, None, sink)
    })
    .await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    let label = format!("Events in {}", ask.place());
    let lines = event_lines(&list.value, ask.name.as_deref(), deps.clock.now());
    Ok(out(
        rows_result(&label, lines),
        ask.in_namespace(),
        label,
        list.freshness,
        list.scope,
    ))
}

async fn pod_logs(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let target = ask.object(ResourceKind::Pod)?;
    let read = deps.backend.log_tail(&target, None, LOG_LINES).await;
    let tail = settle(read, deps.clock.as_ref())?;
    let raw: Vec<String> = tail.value.into_iter().map(|l| l.text).collect();
    let label = format!(
        "Logs of {}, last {LOG_LINES} lines, credentials masked",
        target.name
    );
    Ok(out(
        ReadResult::Logs {
            subject: format!("Logs, {}", target.name),
            tail: LogView::masked("default", &raw),
        },
        SourceTarget::Object(target),
        label,
        tail.freshness,
        tail.scope,
    ))
}

async fn helm_releases(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let read = deps.backend.list_releases(&ask.context, ask.scope()).await;
    let list = settle(read, deps.clock.as_ref())?;
    let mut lines = release_lines(&list.value.rows, ask.name.as_deref());
    if !list.value.unreadable.is_empty() {
        lines.push(format!(
            "{} release revisions could not be decoded",
            list.value.unreadable.len()
        ));
    }
    let label = format!("Helm releases in {}", ask.place());
    let mut output = out(
        rows_result(&label, lines),
        ask.in_namespace(),
        label,
        list.freshness,
        list.scope,
    );
    // A named release is cited as that release, at the revision it was read at, so a rollback
    // can be bound to it.
    if let (Ok(release), Some(row)) = (
        ask.release(),
        list.value
            .rows
            .iter()
            .find(|r| Some(&r.name) == ask.name.as_ref()),
    ) {
        output.target = SourceTarget::Release(release);
        output.revision = Some(row.revision);
    }
    Ok(output)
}

async fn helm_changes(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let release = ask.release()?;
    let now = deps.backend.get_release(&release).await;
    let detail = settle(now, deps.clock.as_ref())?;
    let to = detail.value.row.revision;
    let from = detail
        .value
        .previous_revision()
        .ok_or_else(|| "the release has no earlier revision to compare".to_owned())?;
    let diff = deps.backend.get_release_diff(&release, from, to).await;
    let diff = settle(diff, deps.clock.as_ref())?;
    let label = format!(
        "Helm release {}, revisions {from} and {to}, changed objects only",
        release.name
    );
    let mut output = out(
        rows_result(
            &format!("Helm release {}", release.name),
            diff_lines(&diff.value),
        ),
        SourceTarget::Release(release),
        label,
        detail.freshness.least_fresh(diff.freshness),
        match (&detail.scope, &diff.scope) {
            (ResultScope::Complete, ResultScope::Complete) => ResultScope::Complete,
            (ResultScope::Partial { missing }, _) | (_, ResultScope::Partial { missing }) => {
                ResultScope::Partial {
                    missing: missing.clone(),
                }
            }
        },
    );
    output.revision = Some(to);
    Ok(output)
}

async fn network_policies(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    if ask.name.is_some() {
        let target = ask.object(ResourceKind::NetworkPolicy)?;
        let read = deps.backend.get_kind_detail(&target).await;
        let detail = settle(read, deps.clock.as_ref())?;
        let label = format!("NetworkPolicy {}", target.name);
        let lines = detail_lines(&detail.value, deps.clock.now());
        return Ok(out(
            rows_result(&label, lines),
            SourceTarget::Object(target),
            label,
            detail.freshness,
            detail.scope,
        ));
    }
    let backend = Arc::clone(&deps.backend);
    let (ctx, scope) = (ask.context.clone(), ask.scope());
    let list = first_result(deps, move |sink| {
        backend.watch_kind(ctx, ResourceKind::NetworkPolicy, scope, sink)
    })
    .await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    let label = format!("NetworkPolicies in {}", ask.place());
    let columns = KindList::NetworkPolicies.columns();
    let lines = kind_row_lines(&list.value, columns, deps.clock.now());
    Ok(out(
        rows_result(&label, lines),
        ask.in_namespace(),
        label,
        list.freshness,
        list.scope,
    ))
}

async fn topology(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let backend = Arc::clone(&deps.backend);
    let (ctx, scope) = (ask.context.clone(), ask.scope());
    let list = first_result(deps, move |sink| {
        backend.watch_topology_inputs(ctx, scope, sink)
    })
    .await?;
    let list = settle_list(list, deps.clock.as_ref())?;
    let Some(inputs) = list.value.first() else {
        return Err("the topology read returned nothing".to_owned());
    };
    let lines = topology_lines(&topology_view(inputs, &ask.scope()))?;
    Ok(out(
        rows_result("Topology", lines),
        ask.in_namespace(),
        format!("Topology of {}", ask.place()),
        list.freshness,
        list.scope,
    ))
}

async fn problems(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let (b1, b2, b3, b4) = (
        Arc::clone(&deps.backend),
        Arc::clone(&deps.backend),
        Arc::clone(&deps.backend),
        Arc::clone(&deps.backend),
    );
    let (c1, c2, c3, c4) = (
        ask.context.clone(),
        ask.context.clone(),
        ask.context.clone(),
        ask.context.clone(),
    );
    let (pods, deployments, nodes, events) = futures::join!(
        first_result(deps, move |s| b1.watch_pods(c1, NamespaceScope::All, s)),
        first_result(deps, move |s| b2.watch_deployments(
            c2,
            NamespaceScope::All,
            s
        )),
        first_result(deps, move |s| b3.watch_nodes(c3, s)),
        first_result(deps, move |s| b4.watch_events(
            c4,
            NamespaceScope::All,
            None,
            s
        )),
    );
    let results = ProblemResults {
        pods: pods.ok(),
        deployments: deployments.ok(),
        nodes: nodes.ok(),
        events: events.ok(),
    };
    let now = deps.clock.now();
    let found = problems_of(&ask.context, now, &results)
        .ok_or_else(|| "the problems read had no answer yet".to_owned())?;
    let found = settle_list(found, deps.clock.as_ref())?;
    Ok(out(
        rows_result("Problems", problem_lines(&found.value)),
        SourceTarget::Context(ask.context.clone()),
        "Problems".to_owned(),
        found.freshness,
        found.scope,
    ))
}

async fn secret_key_names(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let target = ask.object(ResourceKind::Secret)?;
    let read = deps.backend.get_secret(&target).await;
    let row = settle(read, deps.clock.as_ref())?;
    Ok(out(
        ReadResult::SecretKeys(secret_keys(&row.value)),
        SourceTarget::Object(target.clone()),
        format!("Secret {}, key names", target.name),
        row.freshness,
        row.scope,
    ))
}

async fn config_key_names(deps: &ReadDeps, ask: &Ask) -> Result<ReadOutput, String> {
    let target = ask.object(ResourceKind::ConfigMap)?;
    let read = deps.backend.get_kind_detail(&target).await;
    let detail = settle(read, deps.clock.as_ref())?;
    let object = format!("{}/{}", ask.namespace()?, target.name);
    let keys = config_keys(&object, &detail.value)
        .ok_or_else(|| "the ConfigMap's keys were not in the answer".to_owned())?;
    Ok(out(
        ReadResult::ConfigKeys(keys),
        SourceTarget::Object(target.clone()),
        format!("ConfigMap {}, key names", target.name),
        detail.freshness,
        detail.scope,
    ))
}
