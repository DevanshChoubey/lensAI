//! The Upgrade check's read of Helm releases (Wave 39, IR-11): for each release, the
//! `apiVersion`, kind and name of the objects in its newest stored manifest. Nothing else of the
//! manifest leaves this module (rule D7), and a release that cannot be read is named, not skipped
//! (rule A1).

use super::manifest::{self, ManifestError};
use super::store::one_revision;
use super::values::manifest_of;
use super::{client_for, secrets};
use crate::backend::BoxFuture;
use futures::StreamExt as _;
use kubecortex_core::{
    ContextId, ManifestObject, QueryResult, ReadScope, ReleaseObjects, ReleaseRef, ResultScope,
};
use kubecortex_kube::client_cache::ClientCache;
use serde_yaml::Value;
use std::sync::Arc;

/// Releases read at once.
const PARALLEL: usize = 8;

/// The objects of one manifest text. A document without an `apiVersion` is `Invalid`: the check
/// could not say anything true about it.
pub(super) fn objects_of(text: &str) -> Result<Vec<ManifestObject>, ManifestError> {
    let objects = manifest::parse(text)?;
    objects
        .into_iter()
        .map(|(key, value)| {
            let api_version = value
                .get("apiVersion")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .ok_or(ManifestError::Invalid)?;
            Ok(ManifestObject {
                api_version: api_version.to_owned(),
                kind: key.kind,
                name: key.name,
                namespace: key.namespace,
            })
        })
        .collect()
}

async fn one_release(
    cache: Arc<ClientCache>,
    context: ContextId,
    namespace: String,
    name: String,
    revision: i64,
) -> Result<ReleaseObjects, String> {
    let release = ReleaseRef {
        context: context.clone(),
        namespace: namespace.clone(),
        name: name.clone(),
    };
    let label = format!("release {name} in {namespace}");
    let client = client_for(&cache, &context, Some(&namespace))
        .await
        .map_err(|e| format!("{label}: {}", e.message))?;
    let api = secrets(client, &release);
    let raw = one_revision(&api, &namespace, &name, revision)
        .await
        .map_err(|_| format!("{label}: revision {revision} could not be read"))?
        .ok_or_else(|| format!("{label}: revision {revision} is not stored"))?;
    let text = manifest_of(&raw).map_err(|why| format!("{label}: {}", why.reason()))?;
    super::assemble::wipe(raw);
    let objects = objects_of(&text).map_err(|why| format!("{label}: {}", why.reason()))?;
    Ok(ReleaseObjects {
        release,
        revision,
        objects,
    })
}

/// The objects of every readable release's newest revision in `scope`.
pub(in crate::kube_backend) fn helm_manifests(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<ReleaseObjects>>> {
    Box::pin(async move {
        let listed = super::list_releases(Arc::clone(&cache), context.clone(), scope).await;
        let (list, partial) = match listed {
            QueryResult::Value(s) => (s.value, s.scope),
            QueryResult::Unsupported { reason } => return QueryResult::Unsupported { reason },
            QueryResult::Error(e) => return QueryResult::Error(e),
        };
        let mut missing = partial.missing().unwrap_or_default();
        missing.extend(list.unreadable.iter().map(|u| {
            format!(
                "release {} in {}: its newest revision could not be read",
                u.name, u.namespace
            )
        }));
        let reads: Vec<_> = futures::stream::iter(list.rows.into_iter().map(|row| {
            one_release(
                Arc::clone(&cache),
                context.clone(),
                row.namespace,
                row.name,
                row.revision,
            )
        }))
        .buffer_unordered(PARALLEL)
        .collect()
        .await;
        let mut releases = Vec::new();
        for read in reads {
            match read {
                Ok(r) => releases.push(r),
                Err(why) => missing.push(why),
            }
        }
        releases.sort_by(|a, b| a.release.cmp(&b.release));
        missing.sort();
        let scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        crate::kube_backend::reads::read_scoped(releases, scope)
    })
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived`. A Helm manifest is `---`-separated Kubernetes objects (Helm
    //! `pkg/action/install.go`, `releaseutil.SplitManifests`), each with `apiVersion`, `kind` and
    //! `metadata.name` (<https://kubernetes.io/docs/concepts/overview/working-with-objects/>).
    use super::{ManifestError, objects_of};

    #[test]
    fn a_manifest_gives_api_version_kind_and_name_and_nothing_else() {
        let text = "\
apiVersion: batch/v1beta1
kind: CronJob
metadata:
  name: nightly
  namespace: shop
spec:
  schedule: \"0 3 * * *\"
  secretLooking: SENTINEL-BODY
---
apiVersion: v1
kind: Service
metadata:
  name: web
";
        let objects = objects_of(text).unwrap();
        assert_eq!(objects.len(), 2);
        let cron = objects.iter().find(|o| o.kind == "CronJob").unwrap();
        assert_eq!(cron.api_version, "batch/v1beta1");
        assert_eq!(cron.namespace.as_deref(), Some("shop"));
        assert!(!format!("{objects:?}").contains("SENTINEL-BODY"));
    }

    #[test]
    fn a_document_without_an_api_version_is_invalid_not_skipped() {
        assert_eq!(
            objects_of("kind: Service\nmetadata:\n  name: web\n"),
            Err(ManifestError::Invalid)
        );
    }

    #[test]
    fn an_empty_manifest_has_no_objects() {
        assert_eq!(objects_of("").unwrap(), Vec::new());
    }
}
