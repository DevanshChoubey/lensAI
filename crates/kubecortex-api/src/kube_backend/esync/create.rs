//! Creating one `ExternalSecret`: first as a server dry run, then for real, both as field manager
//! `kubecortex`. Only an `ExternalSecret` of the target's version, name and namespace is sent
//! (defence in depth: `Api` checks the same), so a Secret can never pass through here.

use crate::backend::BoxFuture;
use crate::esync::kind_refusal;
use crate::kube_backend::classify::query_error;
use crate::kube_backend::kube_error::call;
use crate::kube_backend::net_read::dynamic_api;
use crate::kube_backend::patch_actions::{FIELD_MANAGER, dry_run_result};
use kubecortex_core::esync::{CreateTarget, EsoKind, GROUP};
use kubecortex_core::{ActionOutcome, DryRun, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::api::{DynamicObject, PostParams};
use std::sync::Arc;

fn shown(target: &CreateTarget) -> Target {
    Target {
        context: target.context.clone(),
        namespace: Some(target.namespace.clone()),
        kind: EsoKind::ExternalSecret.kind_name().to_owned(),
        name: Some(target.name.clone()),
    }
}

fn params(dry_run: bool) -> PostParams {
    PostParams {
        dry_run,
        field_manager: Some(FIELD_MANAGER.to_owned()),
    }
}

fn other(target: &Target, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message,
    }
}

/// The object to send, or why not.
fn object_of(target: &CreateTarget, body: &Value) -> Result<DynamicObject, String> {
    if let Some(why) = kind_refusal(target, body) {
        return Err(why);
    }
    serde_json::from_value(body.clone())
        .map_err(|_| "the manifest is not an object the API can take".to_owned())
}

/// The server's dry run of creating the `ExternalSecret`.
pub(in crate::kube_backend) fn create_dry_run(
    cache: Arc<ClientCache>,
    target: &CreateTarget,
    body: &Value,
) -> BoxFuture<Result<DryRun, QueryError>> {
    let (target, body) = (target.clone(), body.clone());
    Box::pin(async move {
        let t = shown(&target);
        let object = object_of(&target, &body).map_err(|m| other(&t, m))?;
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|m| query_error(&t, &m))?;
        let api = dynamic_api(
            client,
            (
                GROUP,
                target.version.name(),
                "ExternalSecret",
                EsoKind::ExternalSecret.plural(),
            ),
            Some(&target.namespace),
        );
        let answer = call(api.create(&params(true), &object)).await.map(|_| {
            format!(
                "Server dry run accepted: ExternalSecret {}/{} ({}) would be created",
                target.namespace,
                target.name,
                target.version.api_version()
            )
        });
        dry_run_result(&t, answer).map_err(|e| *e)
    })
}

/// The real create. An object that already exists is a failure, never an overwrite.
pub(in crate::kube_backend) fn create(
    cache: Arc<ClientCache>,
    target: &CreateTarget,
    body: &Value,
) -> BoxFuture<ActionOutcome> {
    let (target, body) = (target.clone(), body.clone());
    Box::pin(async move {
        let t = shown(&target);
        let object = match object_of(&target, &body) {
            Ok(object) => object,
            Err(message) => return ActionOutcome::Failed(other(&t, message)),
        };
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&t, &message)),
        };
        let api = dynamic_api(
            client,
            (
                GROUP,
                target.version.name(),
                "ExternalSecret",
                EsoKind::ExternalSecret.plural(),
            ),
            Some(&target.namespace),
        );
        match call(api.create(&params(false), &object)).await {
            Ok(_) => ActionOutcome::Done {
                summary: format!(
                    "ExternalSecret {}/{} created",
                    target.namespace, target.name
                ),
            },
            Err(error) if error.status_code() == Some(409) => {
                let mut failure = error.to_query_error(&t);
                failure.kind = QueryErrorKind::Conflict;
                failure.message = format!(
                    "ExternalSecret {}/{} already exists, so nothing was changed",
                    target.namespace, target.name
                );
                ActionOutcome::Failed(failure)
            }
            Err(error) => ActionOutcome::Failed(error.to_query_error(&t)),
        }
    })
}
