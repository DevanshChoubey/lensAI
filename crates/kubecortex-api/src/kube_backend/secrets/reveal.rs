//! The two reads behind a secret reveal (rules A4, A5, D7).

use super::meta::SecretMeta;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::kube_backend::access_review::{Verdict, review};
use crate::kube_backend::classify::query_error;
use crate::kube_backend::kube_error::{CallError, call};
use crate::reveal::{RevealCheck, RevealPermission};
use kubecortex_core::{ObjectRef, QueryError, QueryErrorKind, SecretValue, Target, zero_in_place};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::api::core::v1::Secret;
use kubecortex_kube::kube::{self, Api, Client};
use std::sync::Arc;

/// Whether the secret is still at the version the reveal was confirmed for. `Ok` only when the
/// server reported a version and it is the planned one: an absent version is a mismatch, since
/// nothing proves the object is unchanged.
pub(super) fn version_matches(planned: &str, current: Option<&str>) -> bool {
    current == Some(planned)
}

fn secret_target(target: &ObjectRef) -> Target {
    target_of(target)
}

fn error(kind: QueryErrorKind, target: &ObjectRef, message: impl Into<String>) -> QueryError {
    QueryError {
        kind,
        target: secret_target(target),
        message: message.into(),
    }
}

/// A failed read as an error that cannot carry secret data: the server's own `Status` text and
/// transport errors are shown, but a failure to decode the body is not, because its text may
/// quote part of a value.
fn read_error(failure: &CallError, target: &ObjectRef) -> QueryError {
    match failure {
        CallError::Kube(kube::Error::SerdeError(_)) => error(
            QueryErrorKind::Other,
            target,
            "the server's answer could not be decoded (details withheld: they may quote the secret)",
        ),
        CallError::Kube(_) | CallError::TimedOut => failure.to_query_error(&secret_target(target)),
    }
}

fn needs_namespace(target: &ObjectRef) -> QueryError {
    error(
        QueryErrorKind::Other,
        target,
        format!("Secret {} needs a namespace", target.name),
    )
}

async fn ask_permission(client: Client, namespace: &str, name: &str) -> RevealPermission {
    let attributes = ResourceAttributes {
        namespace: Some(namespace.to_owned()),
        verb: Some("get".to_owned()),
        resource: Some("secrets".to_owned()),
        name: Some(name.to_owned()),
        ..Default::default()
    };
    match review(client, attributes).await {
        Ok(Ok(Verdict::Allowed)) => RevealPermission::Allowed,
        Ok(Ok(Verdict::Denied { reason })) => RevealPermission::Denied {
            reason: if reason.is_empty() {
                "the server did not allow get on this secret".to_owned()
            } else {
                reason
            },
        },
        Ok(Err(problem)) => RevealPermission::Denied { reason: problem },
        Err(failure) => RevealPermission::Denied {
            reason: format!("the permission check failed: {}", failure_text(&failure)),
        },
    }
}

/// The text of a failed call, aimed at no object (the access review is not one).
fn failure_text(failure: &CallError) -> String {
    let none = Target {
        context: kubecortex_core::ContextId(String::new()),
        namespace: None,
        kind: "SelfSubjectAccessReview".to_owned(),
        name: None,
    };
    failure.to_query_error(&none).message
}

/// Reads the secret's resource version, whether `key` exists and its size, and asks the server
/// whether the user may `get` it. Reads no value.
pub(in crate::kube_backend) fn prepare_reveal(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
    key: &str,
) -> BoxFuture<Result<RevealCheck, QueryError>> {
    let (target, key) = (target.clone(), key.to_owned());
    Box::pin(async move {
        let Some(namespace) = target.namespace.clone() else {
            return Err(needs_namespace(&target));
        };
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|message| query_error(&secret_target(&target), &message))?;
        let api: Api<SecretMeta> = Api::namespaced(client.clone(), &namespace);
        let secret = call(api.get(&target.name))
            .await
            .map_err(|failure| read_error(&failure, &target))?;
        let resource_version = secret.metadata.resource_version.clone().ok_or_else(|| {
            error(
                QueryErrorKind::Other,
                &target,
                "the server sent no resourceVersion",
            )
        })?;
        let size = secret
            .data
            .as_ref()
            .and_then(|d| d.get(&key))
            .ok_or_else(|| {
                error(
                    QueryErrorKind::Other,
                    &target,
                    format!("Secret {} has no key {key:?}", target.name),
                )
            })?;
        let bytes = size.0.ok_or_else(|| {
            error(
                QueryErrorKind::Other,
                &target,
                format!("the value of key {key:?} is not base64"),
            )
        })?;
        let permission = ask_permission(client, &namespace, &target.name).await;
        Ok(RevealCheck {
            resource_version,
            bytes,
            permission,
        })
    })
}

/// Overwrites every value the secret holds. Called on every path, so no intermediate copy of a
/// value outlives the call.
fn wipe_values(secret: &mut Secret) {
    for value in secret.data.iter_mut().flat_map(|d| d.values_mut()) {
        zero_in_place(&mut value.0);
    }
}

/// Takes the one key's decoded bytes out of the secret and wipes the rest.
fn take_value(mut secret: Secret, key: &str) -> Option<SecretValue> {
    let taken = secret.data.as_mut().and_then(|d| d.remove(key));
    wipe_values(&mut secret);
    taken.map(|bytes| SecretValue::new(bytes.0))
}

/// Reads the value of one key. The secret must still be at `resource_version`; if not the
/// answer is [`QueryErrorKind::Conflict`] and the newer value is dropped unread (rule A5).
pub(in crate::kube_backend) fn reveal_secret_key(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
    key: &str,
    resource_version: &str,
) -> BoxFuture<Result<SecretValue, QueryError>> {
    let (target, key, planned) = (target.clone(), key.to_owned(), resource_version.to_owned());
    Box::pin(async move {
        let Some(namespace) = target.namespace.clone() else {
            return Err(needs_namespace(&target));
        };
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|message| query_error(&secret_target(&target), &message))?;
        let api: Api<Secret> = Api::namespaced(client, &namespace);
        let mut secret = call(api.get(&target.name))
            .await
            .map_err(|failure| read_error(&failure, &target))?;
        if !version_matches(&planned, secret.metadata.resource_version.as_deref()) {
            wipe_values(&mut secret);
            return Err(error(
                QueryErrorKind::Conflict,
                &target,
                format!(
                    "Secret {} changed since the reveal was confirmed; nothing was shown",
                    target.name
                ),
            ));
        }
        take_value(secret, &key).ok_or_else(|| {
            error(
                QueryErrorKind::Other,
                &target,
                format!("Secret {} has no key {key:?}", target.name),
            )
        })
    })
}
