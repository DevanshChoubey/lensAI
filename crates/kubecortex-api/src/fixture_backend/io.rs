//! The fixture backend's actions, reads and log scripts (rules A4, A5, D3).

use super::{ActionBehavior, FIXTURE_RESOURCE_VERSION, LogStep, Scenario, Step};
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::logs::{LogRequest, LogSink};
use kubecortex_core::{
    Action, ActionOutcome, ContextId, DeploymentRow, DryRun, EventRow, Freshness, LogLine, NodeRow,
    ObjectRef, PodDetail, QueryError, QueryErrorKind, QueryResult, ReadScope, ResourceKind,
    ResultScope, Snapshot, StreamState, Target, sanitize_log_text,
};

fn other(target: &ObjectRef, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message,
    }
}

/// The first row of any step of a script that `pred` accepts.
fn find_row<T>(steps: &[Step<T>], pred: impl Fn(&T) -> bool) -> Option<&T> {
    steps.iter().find_map(|step| match step {
        Step::Rows(rows, _) => rows.iter().find(|row| pred(row)),
        Step::Dropped
        | Step::Failed(..)
        | Step::Unsupported(_)
        | Step::Wait(_)
        | Step::Until(_)
        | Step::Hang => None,
    })
}

/// Whether the scenario has this pod: a scripted detail, a row in any pods step, or a leftover
/// node-shell pod (which `Api::prepare` may delete like any pod).
pub(super) fn has_pod(scenario: &Scenario, namespace: &str, name: &str) -> bool {
    scenario
        .leftover_node_shell_pods
        .iter()
        .any(|pod| pod.namespace == namespace && pod.name == name)
        || scenario
            .pod_details
            .contains_key(&(namespace.to_owned(), name.to_owned()))
        || find_row(&scenario.pods, |p| {
            p.namespace == namespace && p.name == name
        })
        .is_some()
}

fn pod_namespace(target: &ObjectRef) -> Result<&str, Box<QueryError>> {
    match (target.kind, &target.namespace) {
        (ResourceKind::Pod, Some(ns)) => Ok(ns),
        (ResourceKind::Pod, None) => Err(Box::new(other(
            target,
            "a pod needs a namespace".to_owned(),
        ))),
        (
            ResourceKind::Namespace
            | ResourceKind::Event
            | ResourceKind::Deployment
            | ResourceKind::Node
            | ResourceKind::StatefulSet
            | ResourceKind::DaemonSet
            | ResourceKind::Job
            | ResourceKind::CronJob
            | ResourceKind::Service
            | ResourceKind::Ingress
            | ResourceKind::NetworkPolicy
            | ResourceKind::ConfigMap
            | ResourceKind::Secret
            | ResourceKind::HorizontalPodAutoscaler
            | ResourceKind::PersistentVolumeClaim
            | ResourceKind::PersistentVolume
            | ResourceKind::StorageClass
            | ResourceKind::ServiceAccount
            | ResourceKind::RoleBinding
            | ResourceKind::ClusterRoleBinding,
            _,
        ) => Err(Box::new(other(
            target,
            format!("the fixture handles pods only, not {}", target.kind),
        ))),
    }
}

/// What the fixture knows about the target a prepared action is aimed at.
enum Found<'a> {
    Pod,
    Deployment(&'a DeploymentRow),
    Node(&'a NodeRow),
}

fn find<'a>(scenario: &'a Scenario, target: &ObjectRef) -> Result<Found<'a>, Box<QueryError>> {
    let missing = |what: &str| {
        Box::new(other(
            target,
            format!("no {what}{} in the fixture", target.name),
        ))
    };
    match (target.kind, &target.namespace) {
        (ResourceKind::Pod, Some(ns)) if has_pod(scenario, ns, &target.name) => Ok(Found::Pod),
        (ResourceKind::Pod, Some(ns)) => Err(missing(&format!("pod {ns}/"))),
        (ResourceKind::Deployment, Some(ns)) => find_row(&scenario.deployments, |d| {
            &d.namespace == ns && d.name == target.name
        })
        .map(Found::Deployment)
        .ok_or_else(|| missing(&format!("deployment {ns}/"))),
        (ResourceKind::Node, None) => find_row(&scenario.nodes, |n| n.name == target.name)
            .map(Found::Node)
            .ok_or_else(|| missing("node ")),
        (ResourceKind::Pod | ResourceKind::Deployment, None) => Err(Box::new(other(
            target,
            format!("a {} needs a namespace", target.kind),
        ))),
        (ResourceKind::Node, Some(_)) => Err(Box::new(other(
            target,
            "a node has no namespace".to_owned(),
        ))),
        (
            ResourceKind::Namespace
            | ResourceKind::Event
            | ResourceKind::StatefulSet
            | ResourceKind::DaemonSet
            | ResourceKind::Job
            | ResourceKind::CronJob
            | ResourceKind::Service
            | ResourceKind::Ingress
            | ResourceKind::NetworkPolicy
            | ResourceKind::ConfigMap
            | ResourceKind::Secret
            | ResourceKind::HorizontalPodAutoscaler
            | ResourceKind::PersistentVolumeClaim
            | ResourceKind::PersistentVolume
            | ResourceKind::StorageClass
            | ResourceKind::ServiceAccount
            | ResourceKind::RoleBinding
            | ResourceKind::ClusterRoleBinding,
            _,
        ) => Err(Box::new(other(
            target,
            format!(
                "the fixture handles pods, deployments and nodes only, not {}",
                target.kind
            ),
        ))),
    }
}

/// The pods on `node` that a drain would meet: every non-terminated pod in the scenario's pod
/// script, and which of them a budget blocks. The fixture has no owner data, so `DaemonSet` pods
/// are not told apart: it counts every pod on the node.
/// "1 pod", "2 pods", "0 pods": the count with its noun in agreement.
fn pods(count: usize) -> String {
    if count == 1 {
        "1 pod".to_owned()
    } else {
        format!("{count} pods")
    }
}

/// The verb that agrees with `count` pods: "was" for one, "were" otherwise.
fn were(count: usize) -> &'static str {
    if count == 1 { "was" } else { "were" }
}

fn drain_plan(scenario: &Scenario, node: &str) -> (usize, Vec<String>) {
    let total = scenario
        .pods
        .iter()
        .find_map(|step| match step {
            Step::Rows(rows, _) => Some(rows),
            Step::Dropped
            | Step::Failed(..)
            | Step::Unsupported(_)
            | Step::Wait(_)
            | Step::Until(_)
            | Step::Hang => None,
        })
        .and_then(|rows| kubecortex_core::pods_per_node(rows).get(node).copied())
        .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let mut blocked = scenario
        .drain_blocked
        .get(node)
        .cloned()
        .unwrap_or_default();
    blocked.sort();
    (total, blocked)
}

fn dry_run_summary(
    scenario: &Scenario,
    action: Action,
    found: &Found<'_>,
    target: &ObjectRef,
) -> String {
    let name = &target.name;
    match (action, found) {
        (Action::DeletePod, _) => {
            format!("dry run: pod {name} would be deleted; nothing was changed")
        }
        (Action::EvictPod, _) => {
            format!("dry run: the eviction of pod {name} would be allowed; nothing was changed")
        }
        (Action::ScaleDeployment { replicas }, Found::Deployment(d)) => format!(
            "dry run: deployment {name} would scale from {} to {replicas} replicas; nothing was \
             changed",
            d.desired
        ),
        (Action::RestartDeployment, _) => {
            format!("dry run: deployment {name} would be restarted; nothing was changed")
        }
        (Action::CordonNode, Found::Node(n)) if n.unschedulable => {
            format!("dry run: node {name} is already cordoned; nothing would change")
        }
        (Action::CordonNode, _) => {
            format!("dry run: node {name} would be cordoned; nothing was changed")
        }
        (Action::UncordonNode, Found::Node(n)) if !n.unschedulable => {
            format!("dry run: node {name} is not cordoned; nothing would change")
        }
        (Action::UncordonNode, _) => {
            format!("dry run: node {name} would be uncordoned; nothing was changed")
        }
        (Action::DrainNode, _) => {
            let (total, blocked) = drain_plan(scenario, name);
            let evict = total.saturating_sub(blocked.len());
            if blocked.is_empty() {
                format!(
                    "dry run: node {name} would be cordoned and {} evicted; nothing \
                     was changed",
                    pods(evict)
                )
            } else {
                format!(
                    "dry run: node {name} would be cordoned and {} evicted; {} blocked \
                     by a PodDisruptionBudget: {}; nothing was changed",
                    pods(evict),
                    blocked.len(),
                    blocked.join(", ")
                )
            }
        }
        (Action::ScaleDeployment { .. }, Found::Pod | Found::Node(_)) => {
            format!("dry run: {name} would be scaled; nothing was changed")
        }
    }
}

/// Reads the target and answers the dry run the scenario scripts.
pub(super) fn prepare(
    scenario: &Scenario,
    action: Action,
    target: &ObjectRef,
) -> Result<(String, DryRun), Box<QueryError>> {
    let found = find(scenario, target)?;
    let dry_run = match &scenario.actions {
        ActionBehavior::Accept | ActionBehavior::Conflict => DryRun::Accepted {
            summary: dry_run_summary(scenario, action, &found, target),
        },
        ActionBehavior::Reject(kind, message) => DryRun::Rejected(QueryError {
            kind: *kind,
            target: target_of(target),
            message: message.clone(),
        }),
        ActionBehavior::NoDryRun(reason) => DryRun::NotOffered {
            reason: reason.clone(),
        },
    };
    Ok((FIXTURE_RESOURCE_VERSION.to_owned(), dry_run))
}

/// The real call: succeeds only for the version `prepare` returned, and never retries.
pub(super) fn execute(
    scenario: &Scenario,
    action: Action,
    target: &ObjectRef,
    resource_version: &str,
) -> ActionOutcome {
    let conflict = || ActionOutcome::Conflict {
        confirmed_version: resource_version.to_owned(),
        message: match action {
            Action::DeletePod => format!(
                "pod {} changed after it was shown; nothing was deleted",
                target.name
            ),
            Action::EvictPod => format!(
                "pod {} changed after it was shown; nothing was evicted",
                target.name
            ),
            Action::ScaleDeployment { .. }
            | Action::RestartDeployment
            | Action::CordonNode
            | Action::UncordonNode
            | Action::DrainNode => format!(
                "{} {} changed after it was shown; nothing was changed",
                target.kind.as_str().to_lowercase(),
                target.name
            ),
        },
    };
    match &scenario.actions {
        ActionBehavior::Reject(kind, message) => ActionOutcome::Failed(QueryError {
            kind: *kind,
            target: target_of(target),
            message: message.clone(),
        }),
        ActionBehavior::Conflict => conflict(),
        ActionBehavior::Accept | ActionBehavior::NoDryRun(_) => {
            if resource_version != FIXTURE_RESOURCE_VERSION {
                return conflict();
            }
            done(scenario, action, target)
        }
    }
}

fn done(scenario: &Scenario, action: Action, target: &ObjectRef) -> ActionOutcome {
    let name = &target.name;
    let summary = match action {
        Action::DeletePod => format!("pod {name} was deleted"),
        Action::EvictPod => format!("pod {name} was evicted"),
        Action::ScaleDeployment { replicas } => {
            format!("deployment {name} was scaled to {replicas} replicas")
        }
        Action::RestartDeployment => format!("deployment {name} is restarting"),
        Action::CordonNode => format!("node {name} was cordoned"),
        Action::UncordonNode => format!("node {name} was uncordoned"),
        Action::DrainNode => {
            let (total, blocked) = drain_plan(scenario, name);
            let evicted = total.saturating_sub(blocked.len());
            if blocked.is_empty() {
                format!(
                    "node {name} was cordoned and {} {} evicted",
                    pods(evicted),
                    were(evicted)
                )
            } else {
                return ActionOutcome::Partial {
                    done: format!(
                        "node {name} was cordoned and {} {} evicted",
                        pods(evicted),
                        were(evicted)
                    ),
                    remaining: blocked
                        .into_iter()
                        .map(|pod| format!("{pod}: blocked by a PodDisruptionBudget"))
                        .collect(),
                };
            }
        }
    };
    ActionOutcome::Done { summary }
}

pub(super) fn snapshot<T>(value: T) -> QueryResult<T> {
    QueryResult::Value(Snapshot {
        value,
        // `Api` replaces this with the time the read finished (rule A2).
        freshness: Freshness::Snapshot {
            at: super::fixture_epoch(),
        },
        scope: ResultScope::Complete,
    })
}

pub(super) fn get_pod(
    scenario: &Scenario,
    context: &ContextId,
    namespace: &str,
    name: &str,
) -> QueryResult<PodDetail> {
    let leftover = scenario
        .leftover_node_shell_pods
        .iter()
        .find(|pod| pod.namespace == namespace && pod.name == name);
    match scenario
        .pod_details
        .get(&(namespace.to_owned(), name.to_owned()))
    {
        Some(detail) => snapshot(detail.clone()),
        // A node-shell debug pod an earlier session left: the pod `create_node_shell_pod` makes
        // has no owner, so its detail has none.
        None if leftover.is_some() => snapshot(unowned_shell_detail(namespace, name, leftover)),
        None => QueryResult::Unsupported {
            reason: format!("the fixture has no detail for pod {namespace}/{name} on {context}"),
        },
    }
}

pub(super) fn get_yaml(scenario: &Scenario, object: &ObjectRef) -> QueryResult<String> {
    if object.kind == ResourceKind::Secret {
        // As the KubeCortex backend: a Secret's YAML holds its values (rule D7), so it is never read.
        return QueryResult::Error(QueryError {
            kind: QueryErrorKind::Unsupported,
            target: target_of(object),
            message: "A Secret's YAML holds its values, so it is never read or sent anywhere. Use Reveal values on the Secret to see one key at a time."
                .to_owned(),
        });
    }
    if object.kind != ResourceKind::Pod {
        let key = (object.kind, object.namespace.clone(), object.name.clone());
        return match scenario.objects.get(&key) {
            Some(yaml) => snapshot(yaml.clone()),
            None => QueryResult::Unsupported {
                reason: format!(
                    "the fixture has no YAML for {} {} on {}",
                    object.kind, object.name, object.context
                ),
            },
        };
    }
    let namespace = match pod_namespace(object) {
        Ok(ns) => ns,
        Err(error) => return QueryResult::Error(*error),
    };
    match scenario
        .yaml
        .get(&(namespace.to_owned(), object.name.clone()))
    {
        Some(yaml) => snapshot(yaml.clone()),
        None => QueryResult::Unsupported {
            reason: format!(
                "the fixture has no YAML for pod {namespace}/{} on {}",
                object.name, object.context
            ),
        },
    }
}

/// Keeps the events in `scope`, and only those about `involved` when given.
pub(super) fn select_events(
    rows: Vec<EventRow>,
    scope: &ReadScope,
    involved: Option<&ObjectRef>,
) -> Vec<EventRow> {
    rows.into_iter()
        .filter(|e| match scope {
            ReadScope::All => true,
            ReadScope::One(ns) => &e.namespace == ns,
        })
        .filter(|e| {
            involved.is_none_or(|o| {
                e.involved.0 == o.kind.as_str()
                    && e.involved.1 == o.name
                    && o.namespace.as_ref().is_none_or(|ns| ns == &e.namespace)
            })
        })
        .collect()
}

/// Plays the pod's log script into `sink`.
pub(super) fn stream_logs(
    scenario: &Scenario,
    request: &LogRequest,
    target: Target,
    sink: LogSink,
) -> BoxFuture {
    let key = (request.namespace.clone(), request.pod.clone());
    let own = request.container.clone().filter(|_| request.timestamps);
    let own = own.and_then(|c| {
        let key = (key.0.clone(), key.1.clone(), c);
        scenario.ops.container_logs.get(&key)
    });
    let Some(steps) = own.or_else(|| scenario.logs.get(&key)).cloned() else {
        sink.state(StreamState::Failed(QueryError {
            kind: QueryErrorKind::Other,
            message: format!("the fixture has no log script for pod {}/{}", key.0, key.1),
            target,
        }));
        return Box::pin(async {});
    };
    let stamped = request.timestamps;
    let mut written = 0_u64;
    // One line a second, so the lines of several containers have a fixed order.
    let mut stamp = move |text: String| {
        written = written.saturating_add(1);
        let at = super::fixture_epoch() + std::time::Duration::from_secs(written);
        match jiff::Timestamp::try_from(at) {
            Ok(at) if stamped => format!("{at} {text}"),
            Ok(_) | Err(_) => text,
        }
    };
    Box::pin(async move {
        sink.state(StreamState::Open);
        for step in steps {
            match step {
                LogStep::Line(text) => sink.line(stamp(text)),
                LogStep::Burst(count) => {
                    for n in 1..=count {
                        sink.line(stamp(format!("burst line {n} of {count}")));
                    }
                }
                LogStep::Wait(pause) => tokio::time::sleep(pause).await,
                LogStep::End => {
                    sink.state(StreamState::Ended);
                    return;
                }
                LogStep::Fail(kind, message) => {
                    sink.state(StreamState::Failed(QueryError {
                        kind,
                        target,
                        message,
                    }));
                    return;
                }
            }
        }
        // The script ran out: the container is still running and quiet.
        std::future::pending::<()>().await;
    })
}

/// The namespace a scope names; `None` for every namespace.
pub(super) fn scope_namespace(scope: &ReadScope) -> Option<String> {
    match scope {
        ReadScope::All => None,
        ReadScope::One(ns) => Some(ns.clone()),
    }
}

/// The last `lines` lines of the pod's log script, once: every `Line` and `Burst` step up to
/// the first `End` or `Fail`, with no pausing. A pod without a script fails, as for a stream.
pub(super) fn log_tail(
    scenario: Option<&Scenario>,
    pod: &ObjectRef,
    lines: u32,
) -> BoxFuture<QueryResult<Vec<LogLine>>> {
    let key = (pod.namespace.clone().unwrap_or_default(), pod.name.clone());
    let steps = scenario.and_then(|s| s.logs.get(&key)).cloned();
    let pod = pod.clone();
    Box::pin(async move {
        let Some(steps) = steps else {
            return QueryResult::Error(other(
                &pod,
                format!("the fixture has no log script for pod {}/{}", key.0, key.1),
            ));
        };
        let mut all: Vec<String> = Vec::new();
        for step in steps {
            match step {
                LogStep::Line(text) => all.push(text),
                LogStep::Burst(count) => {
                    all.extend((1..=count).map(|n| format!("burst line {n} of {count}")));
                }
                LogStep::Wait(_) => {}
                LogStep::End => break,
                LogStep::Fail(kind, message) => {
                    return QueryResult::Error(QueryError {
                        kind,
                        target: target_of(&pod),
                        message,
                    });
                }
            }
        }
        let keep = usize::try_from(lines).unwrap_or(usize::MAX);
        let skip = all.len().saturating_sub(keep);
        let value = all
            .into_iter()
            .skip(skip)
            .enumerate()
            .map(|(n, text)| LogLine {
                seq: u64::try_from(n).unwrap_or(u64::MAX).saturating_add(1),
                text: sanitize_log_text(text),
                from: None,
            })
            .collect();
        QueryResult::Value(Snapshot {
            value,
            freshness: Freshness::Snapshot {
                at: std::time::UNIX_EPOCH,
            },
            scope: ResultScope::Complete,
        })
    })
}

/// The detail of a leftover node-shell pod: running, privileged, owned by nothing.
fn unowned_shell_detail(
    namespace: &str,
    name: &str,
    leftover: Option<&kubecortex_core::NodeShellPod>,
) -> PodDetail {
    PodDetail {
        row: kubecortex_core::PodRow {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            phase: kubecortex_core::PodPhase::Running,
            status: "Running".to_owned(),
            ready: kubecortex_core::ReadyCount { ready: 1, total: 1 },
            restarts: 0,
            node: leftover.map(|pod| pod.node.clone()),
            created: leftover.and_then(|pod| pod.created),
        },
        labels: std::collections::BTreeMap::new(),
        annotations: std::collections::BTreeMap::new(),
        containers: Vec::new(),
        conditions: Vec::new(),
        owner: None,
        pod_ip: None,
        qos_class: None,
        service_account: None,
    }
}
