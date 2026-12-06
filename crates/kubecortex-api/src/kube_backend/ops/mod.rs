//! Wave 24 over a real cluster: delete any object, scale and restart a `StatefulSet` or
//! `DaemonSet`, add a debug container, run a command without a terminal, and list the pods whose
//! logs a workload has. Every write carries the `resourceVersion` the user confirmed (rules A4,
//! A5).

mod pods;
mod usage;

pub(super) use pods::{add_debug_container, containers_of, debug_started, exec_pipe, pod_now};
pub(super) use usage::pods_usage;

use super::classify::query_error;
use super::kube_error::{CallError, call};
use super::merge_patch::{api_for, other};
use super::patch_actions::{
    Change, dry_run_on, dry_run_result, execute_on, read, restart_stamp, to_value,
};
use crate::backend::BoxFuture;
use crate::merge_patch::target_of_patch;
use crate::ops::OpPreview;
use kubecortex_core::{
    ActionOutcome, Clock, GatedPatchTarget, ObjectFacts, ObjectOp, QueryError, ResourceKind,
    Target, known_kind,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::kube::api::{DeleteParams, DynamicObject, Preconditions, PropagationPolicy};
use std::sync::Arc;

/// The trait methods of the real backend, expanded inside `impl ClusterBackend for KubeBackend`.
macro_rules! op_kube_methods {
    () => {
        fn prepare_object_op(
            &self,
            op: kubecortex_core::ObjectOp,
            target: &kubecortex_core::GatedPatchTarget,
        ) -> BoxFuture<Result<crate::ops::OpPreview, QueryError>> {
            ops::prepare(Arc::clone(&self.cache), Arc::clone(&self.clock), op, target)
        }

        fn execute_object_op(
            &self,
            op: kubecortex_core::ObjectOp,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
        ) -> BoxFuture<ActionOutcome> {
            let (cache, clock) = (Arc::clone(&self.cache), Arc::clone(&self.clock));
            ops::execute(cache, clock, op, target, resource_version)
        }

        fn workload_log_pods(
            &self,
            workload: &ObjectRef,
        ) -> BoxFuture<Result<Vec<crate::workload_logs::LogPod>, QueryError>> {
            workload_owners::workload_log_pods(Arc::clone(&self.cache), workload)
        }

        fn pods_usage(
            &self,
            context: &ContextId,
            scope: kubecortex_core::ReadScope,
        ) -> BoxFuture<QueryResult<Vec<PodUsage>>> {
            ops::pods_usage(Arc::clone(&self.cache), context, scope)
        }

        fn pod_now(&self, pod: &ObjectRef) -> BoxFuture<Result<crate::ops::PodNow, QueryError>> {
            ops::pod_now(Arc::clone(&self.cache), pod)
        }

        fn exec_pipe(
            &self,
            pod: &ObjectRef,
            container: &str,
            argv: Vec<String>,
            stdin: bool,
        ) -> BoxFuture<Result<crate::ops::ExecPipe, QueryError>> {
            ops::exec_pipe(Arc::clone(&self.cache), pod, container, argv, stdin)
        }

        fn add_debug_container(
            &self,
            request: &crate::ops::DebugRequest,
            name: &str,
            resource_version: &str,
            dry_run: bool,
        ) -> BoxFuture<ActionOutcome> {
            let cache = Arc::clone(&self.cache);
            ops::add_debug_container(cache, request, name, resource_version, dry_run)
        }

        fn debug_started(
            &self,
            pod: &ObjectRef,
            container: &str,
        ) -> BoxFuture<crate::ops::DebugStart> {
            ops::debug_started(Arc::clone(&self.cache), pod, container)
        }
    };
}
pub(super) use op_kube_methods;

/// Delete options bound to `version`. The propagation is said, not left to the server: its
/// default differs per kind (a Job's orphans its pods), and the confirmation says they go.
fn delete_params(version: &str, dry_run: bool) -> DeleteParams {
    DeleteParams {
        dry_run,
        propagation_policy: Some(PropagationPolicy::Background),
        preconditions: Some(Preconditions {
            resource_version: Some(version.to_owned()),
            uid: None,
        }),
        ..DeleteParams::default()
    }
}

/// The patch an operation other than a delete sends.
fn change_of(op: ObjectOp, clock: &dyn Clock) -> Result<Option<Change>, String> {
    match op {
        ObjectOp::Delete => Ok(None),
        ObjectOp::Scale { replicas } => i32::try_from(replicas)
            .map(|n| Some(Change::Scale(n)))
            .map_err(|_| format!("{replicas} replicas is more than the API's 32-bit field holds")),
        ObjectOp::Restart => restart_stamp(clock.now()).map(|stamp| Some(Change::Restart(stamp))),
    }
}

pub(super) fn prepare(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    op: ObjectOp,
    target: &GatedPatchTarget,
) -> BoxFuture<Result<OpPreview, QueryError>> {
    let target = target.clone();
    Box::pin(async move {
        preview(&cache, clock.as_ref(), op, &target)
            .await
            .map_err(|e| *e)
    })
}

async fn preview(
    cache: &ClientCache,
    clock: &dyn Clock,
    op: ObjectOp,
    target: &GatedPatchTarget,
) -> Result<OpPreview, Box<QueryError>> {
    let shown = target_of_patch(target);
    let change = change_of(op, clock).map_err(|m| Box::new(other(&shown, m)))?;
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| Box::new(query_error(&shown, &m)))?;
    let api = api_for(client, target);
    let (name, what) = (target.name.as_str(), target.kind.as_str());
    let (object, version) = read(&api, name, &shown, what).await?;
    let value = to_value(&object, &shown)?;
    let dry_run = if let Some(change) = &change {
        dry_run_on(&api, name, &shown, what, change, &version, &value).await?
    } else {
        let answer = call(api.delete(name, &delete_params(&version, true))).await;
        let summary = answer.map(|_| "the server accepts the delete".to_owned());
        dry_run_result(&shown, summary)?
    };
    Ok(OpPreview {
        resource_version: version,
        facts: ObjectFacts::read(&value),
        dry_run,
    })
}

pub(super) fn execute(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    op: ObjectOp,
    target: &GatedPatchTarget,
    resource_version: &str,
) -> BoxFuture<ActionOutcome> {
    let (target, version) = (target.clone(), resource_version.to_owned());
    Box::pin(async move {
        let shown = target_of_patch(&target);
        if version.is_empty() {
            // Without a version the change would be unconditional (rule A5).
            let text = "no resource version was confirmed, so nothing was changed";
            return ActionOutcome::Failed(other(&shown, text));
        }
        let change = match change_of(op, clock.as_ref()) {
            Ok(change) => change,
            Err(message) => return ActionOutcome::Failed(other(&shown, message)),
        };
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&shown, &message)),
        };
        let api = api_for(client, &target);
        if let Some(change) = &change {
            execute_on(api, &target.name, &shown, &target.kind, &version, change).await
        } else {
            let answer = call(api.delete(&target.name, &delete_params(&version, false))).await;
            let left = answer.map(|answer| answer.left().map(|object| left_of(&object)));
            delete_outcome(&shown, &target, &version, left)
        }
    })
}

/// The finalizers an object still has after its delete was accepted.
fn left_of(object: &DynamicObject) -> Vec<String> {
    object.metadata.finalizers.clone().unwrap_or_default()
}

/// The real delete's result (rule A5). `Ok(None)` is an object that is gone; `Ok(Some(_))` one
/// that is still there, with the finalizers it waits for.
fn delete_outcome(
    shown: &Target,
    target: &GatedPatchTarget,
    version: &str,
    answer: Result<Option<Vec<String>>, CallError>,
) -> ActionOutcome {
    let (kind, name) = (&target.kind, &target.name);
    let error = match answer {
        Ok(Some(finalizers)) if !finalizers.is_empty() => {
            return ActionOutcome::Partial {
                done: format!("The server accepted the delete. {name} stays as Terminating until:"),
                remaining: finalizers
                    .iter()
                    .map(|f| format!("{f} is removed"))
                    .collect(),
            };
        }
        Ok(Some(_)) if known_kind(target) == Some(ResourceKind::Namespace) => {
            return ActionOutcome::Done {
                summary: format!("Namespace {name} is being deleted, with everything in it"),
            };
        }
        Ok(Some(_)) => {
            return ActionOutcome::Done {
                summary: format!("Delete of {kind} {name} accepted by the server"),
            };
        }
        Ok(None) => {
            return ActionOutcome::Done {
                summary: format!("{kind} {name} was deleted"),
            };
        }
        Err(error) => error,
    };
    let mut failure = error.to_query_error(shown);
    match error.status_code() {
        Some(409) => {
            return ActionOutcome::Conflict {
                confirmed_version: version.to_owned(),
                message: format!(
                    "{name} changed after you opened this confirmation, so nothing was deleted. \
                     Look at it again, then delete it if you still want to."
                ),
            };
        }
        Some(404) => failure.message = format!("{kind} {name} no longer exists"),
        Some(_) => {}
        None => failure.message.push_str(
            ". The server may or may not have received the delete: look at the object before \
             trying again.",
        ),
    }
    ActionOutcome::Failed(failure)
}

#[cfg(test)]
mod tests;
