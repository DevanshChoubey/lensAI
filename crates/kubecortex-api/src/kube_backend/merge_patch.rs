//! The generic gated merge patch's transport (Wave 10): a JSON merge patch on any object through
//! `Api<DynamicObject>`, first as a server dry run and then for real, both carrying the
//! `metadata.resourceVersion` the user was shown (rules A4, A5, A9). A moved object is `409`,
//! reported as a conflict and never retried. Whether a real API server answers 409 for a stale
//! version in a merge patch is derived from the API concepts page, not yet observed (the same
//! standing note as `patch_actions`; Wave 10e observes it on kind).

use super::classify::query_error;
use super::kube_error::call;
use super::patch_actions::{dry_run_result, patch_outcome, patch_params};
use crate::backend::BoxFuture;
use crate::merge_patch::target_of_patch;
use kubecortex_core::{
    ActionOutcome, DryRun, GatedPatchTarget, QueryError, QueryErrorKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};
use kubecortex_kube::kube::api::{ApiResource, DynamicObject, GroupVersionKind, Patch};
use kubecortex_kube::kube::{Api, Client};
use std::sync::Arc;

pub(super) fn other(shown: &Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: shown.clone(),
        message: message.into(),
    }
}

/// The patch body: `patch` with `metadata.resourceVersion` set to `resource_version`. `Err` says
/// what is wrong without quoting the patch. An empty version would make the patch unconditional
/// (rule A5), so it is refused.
pub(super) fn bound_body(patch: &Value, resource_version: &str) -> Result<Value, String> {
    if resource_version.is_empty() {
        return Err("no resource version was given, so nothing was sent".to_owned());
    }
    let mut body = patch.clone();
    let object = body
        .as_object_mut()
        .ok_or_else(|| "a merge patch must be a JSON object".to_owned())?;
    let metadata = object.entry("metadata").or_insert_with(|| json!({}));
    let metadata = metadata
        .as_object_mut()
        .ok_or_else(|| "the patch's metadata is not an object".to_owned())?;
    metadata.insert("resourceVersion".to_owned(), json!(resource_version));
    Ok(body)
}

pub(super) fn api_for(client: Client, target: &GatedPatchTarget) -> Api<DynamicObject> {
    let resource = ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk(&target.group, &target.version, &target.kind),
        &target.plural,
    );
    match &target.namespace {
        Some(ns) => Api::namespaced_with(client, ns, &resource),
        None => Api::all_with(client, &resource),
    }
}

/// What the dry run's answer shows. `Err` is why it does not show the object (the dry run is
/// then `NotOffered`, failing closed).
pub(super) fn dry_run_summary(
    target: &GatedPatchTarget,
    resource_version: &str,
    answer: &DynamicObject,
) -> Result<String, String> {
    if answer.metadata.name.as_deref() != Some(target.name.as_str()) {
        return Err(format!(
            "the server's dry run response does not show {} {}",
            target.kind, target.name
        ));
    }
    Ok(format!(
        "Server dry run accepted: {} {} would be patched, only if it is still at resource \
         version {resource_version}",
        target.kind, target.name
    ))
}

pub(super) fn prepare_merge_patch(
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
        let answer = call(api.patch(&target.name, &patch_params(true), &Patch::Merge(&body))).await;
        match answer {
            Ok(object) => Ok(match dry_run_summary(&target, &resource_version, &object) {
                Ok(summary) => DryRun::Accepted { summary },
                Err(reason) => DryRun::NotOffered { reason },
            }),
            Err(error) => dry_run_result(&shown, Err(error)).map_err(|e| *e),
        }
    })
}

pub(super) fn gated_merge_patch(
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
        let result = call(api.patch(&target.name, &patch_params(false), &Patch::Merge(&body)))
            .await
            .map(|_| ());
        patch_outcome(
            &shown,
            &target.kind,
            &target.name,
            &resource_version,
            result,
            format!(
                "{} {} patched (bound to resource version {resource_version})",
                target.kind, target.name
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_carries_the_version_and_keeps_the_patch() {
        // derived: Kubernetes API concepts, "Resource versions" and JSON merge patch (RFC 7386):
        // a resourceVersion inside the patch is a precondition and other fields merge in place.
        let body = bound_body(
            &json!({"metadata": {"annotations": {"example.com/refresh": "normal"}}}),
            "812",
        )
        .unwrap();
        assert_eq!(
            body,
            json!({"metadata": {
                "annotations": {"example.com/refresh": "normal"},
                "resourceVersion": "812"
            }})
        );
        let body = bound_body(&json!({"spec": {"suspend": true}}), "9").unwrap();
        assert_eq!(
            body,
            json!({"spec": {"suspend": true}, "metadata": {"resourceVersion": "9"}})
        );
    }

    #[test]
    fn a_stale_version_in_the_patch_is_replaced_by_the_confirmed_one() {
        // derived: rule A5: the patch is bound to the version that was confirmed, whatever the
        // caller put in the body.
        let body = bound_body(&json!({"metadata": {"resourceVersion": "1"}}), "2").unwrap();
        assert_eq!(body, json!({"metadata": {"resourceVersion": "2"}}));
    }

    #[test]
    fn no_version_and_non_objects_send_nothing() {
        // derived: rule A5 (an unversioned patch would be unconditional) and RFC 7386 (a merge
        // patch of a non-object replaces the whole document: refused here).
        assert!(bound_body(&json!({"spec": {}}), "").is_err());
        assert!(bound_body(&json!([1]), "1").is_err());
        assert!(bound_body(&json!({"metadata": 3}), "1").is_err());
    }
}
