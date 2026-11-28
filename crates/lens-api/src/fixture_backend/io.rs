//! The fixture backend's actions, reads and log scripts (rules A4, A5, D3).

use super::{ActionBehavior, FIXTURE_RESOURCE_VERSION, LogStep, Scenario, Step};
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::logs::{LogRequest, LogSink};
use lens_core::{
    Action, ActionOutcome, ContextId, DryRun, EventRow, Freshness, NamespaceScope, ObjectRef,
    PodDetail, QueryError, QueryErrorKind, QueryResult, ResourceKind, ResultScope, Snapshot,
    StreamState, Target,
};

fn other(target: &ObjectRef, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message,
    }
}

/// Whether the scenario has this pod: a scripted detail, or a row in any pods step.
fn has_pod(scenario: &Scenario, namespace: &str, name: &str) -> bool {
    scenario
        .pod_details
        .contains_key(&(namespace.to_owned(), name.to_owned()))
        || scenario.pods.iter().any(|step| match step {
            Step::Rows(rows, _) => rows
                .iter()
                .any(|p| p.namespace == namespace && p.name == name),
            Step::Dropped
            | Step::Failed(..)
            | Step::Unsupported(_)
            | Step::Wait(_)
            | Step::Hang => false,
        })
}

fn pod_namespace(target: &ObjectRef) -> Result<&str, Box<QueryError>> {
    match (target.kind, &target.namespace) {
        (ResourceKind::Pod, Some(ns)) => Ok(ns),
        (ResourceKind::Pod, None) => Err(Box::new(other(
            target,
            "a pod needs a namespace".to_owned(),
        ))),
        (ResourceKind::Namespace | ResourceKind::Event, _) => Err(Box::new(other(
            target,
            format!("the fixture handles pods only, not {}", target.kind),
        ))),
    }
}

/// Reads the pod and answers the dry run the scenario scripts.
pub(super) fn prepare(
    scenario: &Scenario,
    action: Action,
    target: &ObjectRef,
) -> Result<(String, DryRun), Box<QueryError>> {
    let namespace = pod_namespace(target)?;
    if !has_pod(scenario, namespace, &target.name) {
        return Err(Box::new(other(
            target,
            format!("no pod {namespace}/{} in the fixture", target.name),
        )));
    }
    let dry_run = match &scenario.actions {
        ActionBehavior::Accept | ActionBehavior::Conflict => DryRun::Accepted {
            summary: match action {
                Action::DeletePod => format!(
                    "dry run: pod {} would be deleted; nothing was changed",
                    target.name
                ),
            },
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
        message: format!(
            "pod {} changed after it was shown; nothing was deleted",
            target.name
        ),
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
            ActionOutcome::Done {
                summary: match action {
                    Action::DeletePod => format!("pod {} was deleted", target.name),
                },
            }
        }
    }
}

fn snapshot<T>(value: T) -> QueryResult<T> {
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
    match scenario
        .pod_details
        .get(&(namespace.to_owned(), name.to_owned()))
    {
        Some(detail) => snapshot(detail.clone()),
        None => QueryResult::Unsupported {
            reason: format!("the fixture has no detail for pod {namespace}/{name} on {context}"),
        },
    }
}

pub(super) fn get_yaml(scenario: &Scenario, object: &ObjectRef) -> QueryResult<String> {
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
    scope: &NamespaceScope,
    involved: Option<&ObjectRef>,
) -> Vec<EventRow> {
    rows.into_iter()
        .filter(|e| match scope {
            NamespaceScope::All => true,
            NamespaceScope::One(ns) => &e.namespace == ns,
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
    let Some(steps) = scenario.logs.get(&key).cloned() else {
        sink.state(StreamState::Failed(QueryError {
            kind: QueryErrorKind::Other,
            message: format!("the fixture has no log script for pod {}/{}", key.0, key.1),
            target,
        }));
        return Box::pin(async {});
    };
    Box::pin(async move {
        sink.state(StreamState::Open);
        for step in steps {
            match step {
                LogStep::Line(text) => sink.line(text),
                LogStep::Burst(count) => {
                    for n in 1..=count {
                        sink.line(format!("burst line {n} of {count}"));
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
