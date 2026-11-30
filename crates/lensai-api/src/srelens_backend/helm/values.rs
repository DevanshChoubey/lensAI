//! Reads that need more than the summary of a revision: its notes, its manifest, its values
//! (rules A4, A5, D7).

use super::assemble::wipe;
use super::decode::{Unreadable, decode, decode_checked};
use super::rows::RawRevision;
use super::store::one_revision;
use super::stored::{ValuesDoc, WithManifest, WithNotes};
use crate::helm::release_error;
use crate::reveal::RevealPermission;
use crate::srelens_backend::access_review::{Verdict, review};
use crate::srelens_backend::kube_error::CallError;
use lensai_core::{QueryError, QueryErrorKind, ReleaseRef, SecretValue, zero_in_place};
use serde::de::IgnoredAny;
use srelens_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use srelens_kube::k8s_openapi::api::core::v1::Secret;
use srelens_kube::k8s_openapi::serde_json;
use srelens_kube::kube::{Api, Client};

fn data_of(raw: &RawRevision) -> Result<&[u8], Unreadable> {
    raw.data.as_deref().ok_or(Unreadable::NoRelease)
}

/// The chart's notes of one revision.
pub(super) fn notes_of(raw: &RawRevision) -> Result<String, Unreadable> {
    let mut doc: WithNotes = decode_checked(data_of(raw)?, &raw.name, raw.revision)?;
    Ok(doc.take_notes())
}

/// The rendered manifest of one revision, `""` when the chart renders nothing.
pub(super) fn manifest_of(raw: &RawRevision) -> Result<String, Unreadable> {
    let doc: WithManifest = decode_checked(data_of(raw)?, &raw.name, raw.revision)?;
    Ok(doc.manifest.unwrap_or_default())
}

fn call_failure(release: &ReleaseRef, failure: &CallError) -> QueryError {
    failure.to_query_error(&crate::helm::release_target(release))
}

/// Reads revision `revision`'s Secret and returns its manifest. A revision that is not stored
/// or cannot be read is an error naming the revision.
pub(super) async fn manifest_at(
    api: &Api<Secret>,
    release: &ReleaseRef,
    revision: i64,
) -> Result<String, QueryError> {
    let raw = one_revision(api, &release.namespace, &release.name, revision)
        .await
        .map_err(|failure| call_failure(release, &failure))?
        .ok_or_else(|| {
            release_error(
                release,
                QueryErrorKind::Other,
                format!(
                    "revision {revision} of release {} is not stored",
                    release.name
                ),
            )
        })?;
    let result = manifest_of(&raw).map_err(|why| {
        release_error(
            release,
            QueryErrorKind::Other,
            format!("revision {revision} could not be read: {}", why.reason()),
        )
    });
    wipe(raw);
    result
}

/// Asks whether `get secrets` is allowed in `namespace`. Any failure to ask is a denial with the
/// reason, never an allowance.
pub(super) async fn permission(client: Client, namespace: &str) -> RevealPermission {
    let attributes = ResourceAttributes {
        namespace: Some(namespace.to_owned()),
        verb: Some("get".to_owned()),
        resource: Some("secrets".to_owned()),
        ..Default::default()
    };
    match review(client, attributes).await {
        Ok(Ok(Verdict::Allowed)) => RevealPermission::Allowed,
        Ok(Ok(Verdict::Denied { reason })) => RevealPermission::Denied {
            reason: if reason.is_empty() {
                "the server did not allow get on secrets in this namespace".to_owned()
            } else {
                reason
            },
        },
        Ok(Err(problem)) => RevealPermission::Denied { reason: problem },
        Err(failure) => RevealPermission::Denied {
            reason: match failure {
                CallError::TimedOut => "the permission check timed out".to_owned(),
                CallError::Kube(_) => "the permission check failed".to_owned(),
            },
        },
    }
}

/// The user-supplied values of one revision as YAML. The Secret must exist and decode, else
/// [`QueryErrorKind::Conflict`]; no value is in any message.
pub(super) async fn read(
    api: &Api<Secret>,
    release: &ReleaseRef,
    revision: i64,
) -> Result<SecretValue, QueryError> {
    let conflict = |why: &str| {
        release_error(
            release,
            QueryErrorKind::Conflict,
            format!(
                "revision {revision} of release {} {why}; nothing was shown",
                release.name
            ),
        )
    };
    let raw = one_revision(api, &release.namespace, &release.name, revision)
        .await
        .map_err(|failure| call_failure(release, &failure))?
        .ok_or_else(|| conflict("is no longer stored"))?;
    let result = values_yaml(&raw).map_err(|why| conflict(&format!("could not be read: {why}")));
    wipe(raw);
    result
}

fn values_yaml(raw: &RawRevision) -> Result<SecretValue, &'static str> {
    let data = data_of(raw).map_err(Unreadable::reason)?;
    // The name, revision and status are checked first, so values of another revision cannot be
    // shown under this one's name.
    decode_checked::<IgnoredAny, IgnoredAny>(data, &raw.name, raw.revision)
        .map_err(Unreadable::reason)?;
    let doc: ValuesDoc = decode(data).map_err(Unreadable::reason)?;
    let supplied = doc
        .config
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
    let yaml =
        serde_yaml::to_string(&supplied).map_err(|_| "its values could not be written as YAML")?;
    let mut bytes = yaml.into_bytes();
    let value = SecretValue::new(bytes.clone());
    zero_in_place(&mut bytes);
    Ok(value)
}
