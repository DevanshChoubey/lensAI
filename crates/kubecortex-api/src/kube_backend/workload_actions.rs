//! Wave 40 over a real cluster: create a Job from a `CronJob`, suspend or resume it, set the
//! image of containers. Every write is a server dry run (`dryRun=All`) first and then the real
//! call, as field manager `kubecortex`, bound to the version the user was shown (rules A4, A5).
//! A patch carries that version in `metadata.resourceVersion`; a create has none to carry, so the
//! `CronJob` is read again and a moved one is a conflict, never a retry.

use super::classify::query_error;
use super::kube_error::{CallError, call};
use super::merge_patch::{api_for, other};
use super::patch_actions::{
    Change, FIELD_MANAGER, dry_run_on, dry_run_result, execute_on, patch_outcome, read, to_value,
};
use crate::backend::BoxFuture;
use crate::workload::{WorkloadPreview, shown};
use kubecortex_core::{
    ActionFacts, ActionOutcome, DryRun, GatedPatchTarget, QueryError, WorkloadAction,
    job_from_cronjob,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::api::{DynamicObject, PostParams};
use std::sync::Arc;

/// The trait methods of the real backend, expanded inside `impl ClusterBackend for KubeBackend`.
macro_rules! workload_kube_methods {
    () => {
        fn prepare_workload_action(
            &self,
            action: &kubecortex_core::WorkloadAction,
            target: &kubecortex_core::GatedPatchTarget,
        ) -> BoxFuture<Result<crate::workload::WorkloadPreview, QueryError>> {
            workload_actions::prepare(Arc::clone(&self.cache), action.clone(), target.clone())
        }

        fn execute_workload_action(
            &self,
            action: &kubecortex_core::WorkloadAction,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
        ) -> BoxFuture<ActionOutcome> {
            let version = resource_version.to_owned();
            workload_actions::execute(
                Arc::clone(&self.cache),
                action.clone(),
                target.clone(),
                version,
            )
        }
    };
}
pub(super) use workload_kube_methods;

/// The patch a non-trigger action sends.
fn change_of(action: &WorkloadAction) -> Option<Change> {
    match action {
        WorkloadAction::TriggerCronJob { .. } => None,
        WorkloadAction::SuspendCronJob => Some(Change::Suspend(true)),
        WorkloadAction::ResumeCronJob => Some(Change::Suspend(false)),
        WorkloadAction::SetImage { changes } => Some(Change::SetImage(
            changes
                .iter()
                .map(|c| (c.container.clone(), c.to.clone()))
                .collect(),
        )),
    }
}

/// Where the Job of a trigger goes.
/// The dry run summary of a Wave 40 patch (the rest are `patch_actions::dry_run_summary`'s).
pub(super) fn accepted_words(change: &Change, what: &str, name: &str) -> String {
    let (path, tail) = match change {
        Change::SetImage(_) => (
            "spec.template.spec.containers[].image",
            " It does not check that the image exists or can be pulled.",
        ),
        Change::Suspend(_) => ("spec.suspend", ""),
        // Not Wave 40 patches: `patch_actions` words them itself.
        Change::Scale(_) | Change::Restart(_) | Change::Unschedulable(_) => {
            ("the patched field", "")
        }
    };
    format!(
        "accepted. The patch of {what} {name} ({path}, field manager {FIELD_MANAGER}) passed \
         validation and admission. It checks the request, not what the controller will do.{tail}"
    )
}

/// What a confirmed Wave 40 patch says once the server took it.
pub(super) fn done_words(change: &Change, what: &str, name: &str) -> String {
    match change {
        Change::Suspend(true) => {
            format!("{what} {name} is suspended: no Job is created on schedule until it is resumed")
        }
        Change::Suspend(false) => {
            format!("{what} {name} is resumed: it schedules again from its next time")
        }
        Change::SetImage(_) => format!(
            "Image of {what} {name} patched. The rollout is the controller's; the pane shows it \
             as it reports"
        ),
        // Not Wave 40 patches: `patch_actions` words them itself.
        Change::Scale(_) | Change::Restart(_) | Change::Unschedulable(_) => {
            format!("{what} {name} patched")
        }
    }
}

fn job_target(cronjob: &GatedPatchTarget, job: &str) -> GatedPatchTarget {
    GatedPatchTarget {
        context: cronjob.context.clone(),
        group: "batch".to_owned(),
        version: "v1".to_owned(),
        kind: "Job".to_owned(),
        plural: "jobs".to_owned(),
        namespace: cronjob.namespace.clone(),
        name: job.to_owned(),
    }
}

fn post_params(dry_run: bool) -> PostParams {
    PostParams {
        dry_run,
        field_manager: Some(FIELD_MANAGER.to_owned()),
    }
}

/// The Job as an object the client sends, built from the `CronJob` as it was read.
fn job_object(
    cronjob: &Value,
    job: &str,
    shown: &kubecortex_core::Target,
) -> Result<DynamicObject, Box<QueryError>> {
    let manifest =
        job_from_cronjob(cronjob, job).map_err(|e| Box::new(other(shown, e.to_string())))?;
    serde_json::from_value(manifest)
        .map_err(|_| Box::new(other(shown, "the Job could not be built from the CronJob")))
}

pub(super) fn prepare(
    cache: Arc<ClientCache>,
    action: WorkloadAction,
    target: GatedPatchTarget,
) -> BoxFuture<Result<WorkloadPreview, QueryError>> {
    Box::pin(async move { preview(&cache, &action, &target).await.map_err(|e| *e) })
}

async fn preview(
    cache: &ClientCache,
    action: &WorkloadAction,
    target: &GatedPatchTarget,
) -> Result<WorkloadPreview, Box<QueryError>> {
    let shown = shown(target);
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| Box::new(query_error(&shown, &m)))?;
    let api = api_for(client.clone(), target);
    let (name, what) = (target.name.as_str(), target.kind.as_str());
    let (object, version) = read(&api, name, &shown, what).await?;
    let value = to_value(&object, &shown)?;
    let dry_run = match (action, change_of(action)) {
        (WorkloadAction::TriggerCronJob { job_name }, _) => {
            let job = job_object(&value, job_name, &shown)?;
            let jobs = api_for(client, &job_target(target, job_name));
            match call(jobs.create(&post_params(true), &job)).await {
                Ok(done) if done.metadata.name.as_deref() == Some(job_name.as_str()) => {
                    let ns = target.namespace.as_deref().unwrap_or_default();
                    DryRun::Accepted {
                        summary: format!(
                            "accepted. Job {ns}/{job_name} passed validation \
                             and admission and would be created (field manager \
                             {FIELD_MANAGER}). It checks the request, not whether the Job's pod \
                             will run."
                        ),
                    }
                }
                Ok(_) => DryRun::NotOffered {
                    reason: format!("the server's dry run response does not show Job {job_name}"),
                },
                Err(error) => dry_run_result(&shown, Err(error))?,
            }
        }
        (_, Some(change)) => {
            dry_run_on(&api, name, &shown, what, &change, &version, &value).await?
        }
        (_, None) => DryRun::NotOffered {
            reason: "this action has no dry run here".to_owned(),
        },
    };
    Ok(WorkloadPreview {
        resource_version: version,
        facts: ActionFacts::read(&value),
        dry_run,
    })
}

pub(super) fn execute(
    cache: Arc<ClientCache>,
    action: WorkloadAction,
    target: GatedPatchTarget,
    version: String,
) -> BoxFuture<ActionOutcome> {
    Box::pin(async move {
        let shown = shown(&target);
        if version.is_empty() {
            // Without a version the change would be unconditional (rule A5).
            let text = "no resource version was confirmed, so nothing was changed";
            return ActionOutcome::Failed(other(&shown, text));
        }
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&shown, &message)),
        };
        let api = api_for(client.clone(), &target);
        match (&action, change_of(&action)) {
            (WorkloadAction::TriggerCronJob { job_name }, _) => {
                trigger(client, &api, &target, job_name, &version).await
            }
            (_, Some(change)) => {
                execute_on(api, &target.name, &shown, &target.kind, &version, &change).await
            }
            (_, None) => ActionOutcome::Failed(other(&shown, "this action has nothing to send")),
        }
    })
}

/// Creates the Job, if the `CronJob` is still at the version the user confirmed.
async fn trigger(
    client: kubecortex_kube::kube::Client,
    cronjobs: &kubecortex_kube::kube::Api<DynamicObject>,
    target: &GatedPatchTarget,
    job_name: &str,
    version: &str,
) -> ActionOutcome {
    let shown = shown(target);
    let (object, now) = match read(cronjobs, &target.name, &shown, &target.kind).await {
        Ok(read) => read,
        Err(error) => return ActionOutcome::Failed(*error),
    };
    if now != version {
        return ActionOutcome::Conflict {
            confirmed_version: version.to_owned(),
            message: format!(
                "CronJob {} changed after you opened this confirmation, so no Job was created. \
                 Look at it again, then trigger it if you still want to.",
                target.name
            ),
        };
    }
    let built = to_value(&object, &shown).and_then(|v| job_object(&v, job_name, &shown));
    let job = match built {
        Ok(job) => job,
        Err(error) => return ActionOutcome::Failed(*error),
    };
    let jobs = api_for(client, &job_target(target, job_name));
    let ns = target.namespace.as_deref().unwrap_or_default();
    match call(jobs.create(&post_params(false), &job)).await {
        Err(error) if error.status_code() == Some(409) => {
            ActionOutcome::Failed(already_exists(&error, &shown, ns, job_name))
        }
        result => patch_outcome(
            &shown,
            "CronJob",
            &target.name,
            version,
            result.map(|_| ()),
            format!(
                "Job {ns}/{job_name} created from CronJob {}. The CronJob's schedule and last \
                 run time are unchanged; the Job shows under its runs when the controller \
                 reports it",
                target.name
            ),
        ),
    }
}

/// A create that the server refused with 409: the Job's name is taken (a create carries no
/// version, so this is not the conflict of rule A5).
fn already_exists(
    error: &CallError,
    shown: &kubecortex_core::Target,
    ns: &str,
    job_name: &str,
) -> QueryError {
    let mut failure = error.to_query_error(shown);
    failure.message = format!(
        "Job {ns}/{job_name} already exists, so nothing was created. A Job from this CronJob \
         was already triggered in the same minute; wait a minute, or look at the existing Job."
    );
    failure
}

#[cfg(test)]
mod tests;
