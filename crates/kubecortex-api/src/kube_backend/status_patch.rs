//! The gated merge patch sent to the `status` subresource (Wave 10): Argo Rollouts' promote,
//! abort and retry change `status`, which a main-resource patch ignores on a custom resource
//! with a status subresource (Kubernetes docs, "Custom Resources: Status subresource", derived).
//! Same dry run, same version binding and same 409 handling as `merge_patch`.

use super::classify::query_error;
use super::kube_error::call;
use super::merge_patch::{api_for, bound_body, dry_run_summary, other};
use super::patch_actions::{dry_run_result, patch_outcome, patch_params};
use crate::backend::BoxFuture;
use crate::merge_patch::target_of_patch;
use kubecortex_core::{ActionOutcome, DryRun, GatedPatchTarget, QueryError};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::Value;
use kubecortex_kube::kube::api::Patch;
use std::sync::Arc;

pub(super) fn prepare_status_patch(
    cache: Arc<ClientCache>,
    target: &GatedPatchTarget,
    resource_version: &str,
    patch: &Value,
) -> BoxFuture<Result<DryRun, QueryError>> {
    let target = target.clone();
    let resource_version = resource_version.to_owned();
    let patch = patch.clone();
    Box::pin(async move {
        let shown = target_of_patch(&target);
        let body = bound_body(&patch, &resource_version).map_err(|m| other(&shown, m))?;
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|m| query_error(&shown, &m))?;
        let api = api_for(client, &target);
        let answer =
            call(api.patch_status(&target.name, &patch_params(true), &Patch::Merge(&body)))
                .await
                .map(|object| dry_run_summary(&target, &resource_version, &object));
        match answer {
            Ok(Ok(summary)) => Ok(DryRun::Accepted { summary }),
            Ok(Err(reason)) => Ok(DryRun::NotOffered { reason }),
            Err(error) => dry_run_result(&shown, Err(error)).map_err(|e| *e),
        }
    })
}

pub(super) fn gated_status_patch(
    cache: Arc<ClientCache>,
    target: &GatedPatchTarget,
    resource_version: &str,
    patch: &Value,
) -> BoxFuture<ActionOutcome> {
    let target = target.clone();
    let resource_version = resource_version.to_owned();
    let patch = patch.clone();
    Box::pin(async move {
        let shown = target_of_patch(&target);
        let body = match bound_body(&patch, &resource_version) {
            Ok(body) => body,
            Err(message) => return ActionOutcome::Failed(other(&shown, message)),
        };
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&shown, &message)),
        };
        let api = api_for(client, &target);
        let result =
            call(api.patch_status(&target.name, &patch_params(false), &Patch::Merge(&body)))
                .await
                .map(|_| ());
        patch_outcome(
            &shown,
            &target.kind,
            &target.name,
            &resource_version,
            result,
            format!(
                "{} {} status patched (bound to resource version {resource_version})",
                target.kind, target.name
            ),
        )
    })
}
