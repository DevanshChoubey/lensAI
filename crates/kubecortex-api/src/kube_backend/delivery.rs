//! The delivery reads of the KubeCortex backend (Wave 10): one custom object fresh, Argo CD's
//! tracking method (`argocd-cm`), the Argo CD Secrets reduced to metadata (rule D7), the labels
//! and annotations of one object, and per-kind presence.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once"
)]

use super::access_review::{Verdict, review};
use super::classify::query_error;
use super::custom::convert;
use super::kube_error::call;
use super::operators::{served_versions, unreadable_or_error};
use super::reads::{dynamic_api, read_value};
use crate::backend::BoxFuture;
use kubecortex_core::{
    Access, ArgoSecrets, ArgoTracking, ContextId, CrdKind, CrdSeen, CustomObject, KindPresence,
    KindProbe, ObjectMarks, ObjectRef, QueryError, QueryErrorKind, QueryResult, RawArgoSecret,
    Target, TrackingKnowledge,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use kubecortex_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use kubecortex_kube::kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kubecortex_kube::kube::{Api, Client};
use std::collections::BTreeMap;
use std::sync::Arc;

const TRACKING_KEY: &str = "application.resourceTrackingMethod";
const INSTANCE_LABEL_KEY: &str = "application.instanceLabelKey";
const ARGO_CONFIG_MAP: &str = "argocd-cm";

fn target_of(
    context: &ContextId,
    namespace: Option<&str>,
    kind: &str,
    name: Option<&str>,
) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: kind.to_owned(),
        name: name.map(str::to_owned),
    }
}

/// One custom object, read now.
pub(super) fn get_custom_object(
    cache: Arc<ClientCache>,
    context: &ContextId,
    crd: &CrdKind,
    namespace: Option<&str>,
    name: &str,
) -> BoxFuture<QueryResult<CustomObject>> {
    let context = context.clone();
    let crd = crd.clone();
    let namespace = namespace.map(str::to_owned);
    let name = name.to_owned();
    Box::pin(async move {
        let shown = target_of(&context, namespace.as_deref(), &crd.kind, Some(&name));
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let resource = ApiResource::from_gvk_with_plural(
            &GroupVersionKind::gvk(&crd.group, &crd.version, &crd.kind),
            &crd.plural,
        );
        let api: Api<DynamicObject> = match (&namespace, crd.namespaced) {
            (Some(ns), true) => Api::namespaced_with(client, ns, &resource),
            (Some(_) | None, _) => Api::all_with(client, &resource),
        };
        match call(api.get(&name)).await {
            Ok(object) => match convert(&object).1 {
                Ok(row) => read_value(row),
                Err(problem) => QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target: shown,
                    message: format!(
                        "{} cannot be shown exactly: {}",
                        problem.name, problem.problem
                    ),
                }),
            },
            Err(error) => QueryResult::Error(error.to_query_error(&shown)),
        }
    })
}

/// The tracking method named by the `argocd-cm` data. `Unknown` when the key is absent or holds
/// a value the app does not know (rule A1).
fn tracking_of(data: &BTreeMap<String, String>) -> TrackingKnowledge {
    match data.get(TRACKING_KEY).map(String::as_str) {
        Some("annotation") => TrackingKnowledge::Known(ArgoTracking::Annotation),
        Some("annotation+label") => TrackingKnowledge::Known(ArgoTracking::AnnotationAndLabel),
        Some("label") => TrackingKnowledge::Known(ArgoTracking::Label {
            instance_label_key: data
                .get(INSTANCE_LABEL_KEY)
                .filter(|k| !k.is_empty())
                .cloned()
                .unwrap_or_else(|| kubecortex_core::ARGO_DEFAULT_INSTANCE_LABEL.to_owned()),
        }),
        Some(other) => TrackingKnowledge::Unknown {
            reason: format!(
                "{TRACKING_KEY} is '{other}' in {ARGO_CONFIG_MAP}, which the app does not know"
            ),
        },
        None => TrackingKnowledge::Unknown {
            reason: format!("{ARGO_CONFIG_MAP} does not set {TRACKING_KEY}"),
        },
    }
}

/// Argo CD's tracking method from its `ConfigMap`, looked up by name in every namespace the user
/// may list. A refusal, no `ConfigMap` or several is `Unknown` with the reason.
pub(super) fn argo_tracking(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<TrackingKnowledge>> {
    let context = context.clone();
    Box::pin(async move {
        let shown = target_of(&context, None, "ConfigMap", Some(ARGO_CONFIG_MAP));
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let api: Api<ConfigMap> = Api::all(client);
        let params = ListParams::default().fields(&format!("metadata.name={ARGO_CONFIG_MAP}"));
        match call(api.list(&params)).await {
            Ok(list) => {
                let mut found = list.items.into_iter();
                match (found.next(), found.next()) {
                    (Some(map), None) => read_value(tracking_of(&map.data.unwrap_or_default())),
                    (None, _) => read_value(TrackingKnowledge::Unknown {
                        reason: format!("no {ARGO_CONFIG_MAP} ConfigMap was found"),
                    }),
                    (Some(_), Some(_)) => read_value(TrackingKnowledge::Unknown {
                        reason: format!("more than one {ARGO_CONFIG_MAP} ConfigMap was found"),
                    }),
                }
            }
            Err(error) if error.status_code() == Some(403) => {
                read_value(TrackingKnowledge::Unknown {
                    reason: format!(
                        "the user may not list ConfigMaps, so {ARGO_CONFIG_MAP} was not read"
                    ),
                })
            }
            Err(error) => QueryResult::Error(error.to_query_error(&shown)),
        }
    })
}

/// The Argo CD Secrets of every namespace the user may list, reduced to the allowed keys at the
/// moment they are read. No other value is kept (rule D7).
pub(super) fn argo_secrets(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<ArgoSecrets>> {
    let context = context.clone();
    Box::pin(async move {
        let shown = target_of(&context, None, "Secret", None);
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let api: Api<Secret> = Api::all(client);
        let params = ListParams::default().labels(kubecortex_core::ARGO_SECRET_TYPE_LABEL);
        match call(api.list(&params)).await {
            Ok(list) => {
                let raw = list.items.iter().filter_map(project).collect();
                read_value(ArgoSecrets::from_raw(raw))
            }
            Err(error) => QueryResult::Error(error.to_query_error(&shown)),
        }
    })
}

fn project(secret: &Secret) -> Option<RawArgoSecret> {
    let labels = secret.metadata.labels.clone().unwrap_or_default();
    let data: BTreeMap<String, Vec<u8>> = secret
        .data
        .iter()
        .flatten()
        .filter(|(k, _)| kubecortex_core::ALLOWED_SECRET_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.0.clone()))
        .collect();
    RawArgoSecret::project(
        secret.metadata.namespace.as_deref().unwrap_or(""),
        secret.metadata.name.as_deref().unwrap_or(""),
        &labels,
        &data,
    )
}

/// The labels and annotations of one object.
pub(super) fn object_marks(
    cache: Arc<ClientCache>,
    object: &ObjectRef,
) -> BoxFuture<QueryResult<ObjectMarks>> {
    let object = object.clone();
    Box::pin(async move {
        let shown = target_of(
            &object.context,
            object.namespace.as_deref(),
            object.kind.as_str(),
            Some(&object.name),
        );
        let client = match cache.get(&object.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let api = match dynamic_api(client, &object) {
            Ok(api) => api,
            Err(error) => return QueryResult::Error(*error),
        };
        match call(api.get(&object.name)).await {
            Ok(found) => read_value(ObjectMarks {
                labels: found.metadata.labels.unwrap_or_default(),
                annotations: found.metadata.annotations.unwrap_or_default(),
            }),
            Err(error) => QueryResult::Error(error.to_query_error(&shown)),
        }
    })
}

pub(super) async fn probe_one(
    client: Client,
    context: &ContextId,
    probe: &KindProbe,
) -> Result<KindPresence, QueryError> {
    let shown = target_of(
        context,
        None,
        "CustomResourceDefinition",
        Some(&probe.crd_name),
    );
    let crds: Api<CustomResourceDefinition> = Api::all(client.clone());
    let seen = match call(crds.get_opt(&probe.crd_name)).await {
        Ok(None) => CrdSeen::Absent,
        Ok(Some(crd)) => {
            let served = served_versions(&crd);
            let attributes = ResourceAttributes {
                verb: Some("list".to_owned()),
                group: Some(probe.group.clone()),
                resource: Some(probe.plural.clone()),
                ..Default::default()
            };
            match review(client, attributes).await {
                Ok(Ok(Verdict::Allowed)) => CrdSeen::Present {
                    served,
                    access: Access::Listable,
                },
                Ok(Ok(Verdict::Denied { .. })) => CrdSeen::Present {
                    served,
                    access: Access::Forbidden,
                },
                Ok(Err(problem)) => CrdSeen::Unreadable { reason: problem },
                Err(failure) => return Err(failure.to_query_error(&shown)),
            }
        }
        Err(error) => {
            return unreadable_or_error(&error, &shown).map(|presence| KindPresence {
                kind: probe.label.clone(),
                presence,
            });
        }
    };
    Ok(KindPresence::judge(probe, seen))
}

/// Whether each probed kind is installed and readable, in the order given.
pub(super) fn delivery_kinds(
    cache: Arc<ClientCache>,
    context: &ContextId,
    probes: Vec<KindProbe>,
) -> BoxFuture<QueryResult<Vec<KindPresence>>> {
    let context = context.clone();
    Box::pin(async move {
        let first = target_of(&context, None, "CustomResourceDefinition", None);
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&first, &message)),
        };
        let mut out = Vec::with_capacity(probes.len());
        for probe in &probes {
            match probe_one(client.clone(), &context, probe).await {
                Ok(presence) => out.push(presence),
                Err(error) => return QueryResult::Error(error),
            }
        }
        read_value(out)
    })
}

/// The delivery reads of `ClusterBackend`, for `KubeBackend`'s impl.
macro_rules! kube_delivery_methods {
    () => {
        fn get_custom_object(
            &self,
            context: &ContextId,
            crd: &CrdKind,
            namespace: Option<&str>,
            name: &str,
        ) -> BoxFuture<QueryResult<kubecortex_core::CustomObject>> {
            delivery::get_custom_object(Arc::clone(&self.cache), context, crd, namespace, name)
        }

        fn prepare_status_patch(
            &self,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
            patch: &serde_json::Value,
        ) -> BoxFuture<Result<kubecortex_core::DryRun, QueryError>> {
            status_patch::prepare_status_patch(
                Arc::clone(&self.cache),
                target,
                resource_version,
                patch,
            )
        }

        fn gated_status_patch(
            &self,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
            patch: &serde_json::Value,
        ) -> BoxFuture<kubecortex_core::ActionOutcome> {
            status_patch::gated_status_patch(
                Arc::clone(&self.cache),
                target,
                resource_version,
                patch,
            )
        }

        fn argo_tracking(
            &self,
            context: &ContextId,
        ) -> BoxFuture<QueryResult<kubecortex_core::TrackingKnowledge>> {
            delivery::argo_tracking(Arc::clone(&self.cache), context)
        }

        fn argo_secrets(
            &self,
            context: &ContextId,
        ) -> BoxFuture<QueryResult<kubecortex_core::ArgoSecrets>> {
            delivery::argo_secrets(Arc::clone(&self.cache), context)
        }

        fn object_marks(
            &self,
            target: &kubecortex_core::ObjectRef,
        ) -> BoxFuture<QueryResult<kubecortex_core::ObjectMarks>> {
            delivery::object_marks(Arc::clone(&self.cache), target)
        }

        fn delivery_kinds(
            &self,
            context: &ContextId,
            probes: Vec<kubecortex_core::KindProbe>,
        ) -> BoxFuture<QueryResult<Vec<kubecortex_core::KindPresence>>> {
            delivery::delivery_kinds(Arc::clone(&self.cache), context, probes)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn the_tracking_method_is_read_and_anything_else_is_unknown() {
        // provenance: `pending` verification. Recalled from the Argo CD docs "Resource Tracking"
        // (argo-cd.readthedocs.io, operator manual; not re-read this session, no network): the
        // key is `application.resourceTrackingMethod` in argocd-cm with values `label`,
        // `annotation` and `annotation+label`; the label key is `application.instanceLabelKey`.
        assert_eq!(
            tracking_of(&data(&[(TRACKING_KEY, "annotation")])),
            TrackingKnowledge::Known(ArgoTracking::Annotation)
        );
        assert_eq!(
            tracking_of(&data(&[(TRACKING_KEY, "annotation+label")])),
            TrackingKnowledge::Known(ArgoTracking::AnnotationAndLabel)
        );
        assert_eq!(
            tracking_of(&data(&[
                (TRACKING_KEY, "label"),
                (INSTANCE_LABEL_KEY, "team/app")
            ])),
            TrackingKnowledge::Known(ArgoTracking::Label {
                instance_label_key: "team/app".to_owned()
            })
        );
        assert!(matches!(
            tracking_of(&data(&[])),
            TrackingKnowledge::Unknown { .. }
        ));
        assert!(matches!(
            tracking_of(&data(&[(TRACKING_KEY, "magic")])),
            TrackingKnowledge::Unknown { .. }
        ));
    }

    #[test]
    fn a_secret_is_cut_down_to_the_allowed_keys_before_it_leaves_this_module() {
        // derived: rule D7 (no secret value leaves the backend) and the key list in
        // `kubecortex_core::ALLOWED_SECRET_KEYS`: `password` and `sshPrivateKey` are never copied.
        let secret = Secret {
            metadata: kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta {
                name: Some("repo-1".into()),
                namespace: Some("argocd".into()),
                labels: Some(BTreeMap::from([(
                    kubecortex_core::ARGO_SECRET_TYPE_LABEL.to_owned(),
                    "repository".to_owned(),
                )])),
                ..Default::default()
            },
            data: Some(BTreeMap::from([
                (
                    "url".to_owned(),
                    kubecortex_kube::k8s_openapi::ByteString(
                        b"https://git.example.com/a.git".to_vec(),
                    ),
                ),
                (
                    "password".to_owned(),
                    kubecortex_kube::k8s_openapi::ByteString(b"hunter2".to_vec()),
                ),
                (
                    "sshPrivateKey".to_owned(),
                    kubecortex_kube::k8s_openapi::ByteString(b"KEY".to_vec()),
                ),
            ])),
            ..Default::default()
        };
        let raw = project(&secret).unwrap();
        assert_eq!(raw.fields.keys().collect::<Vec<_>>(), vec!["url"]);
        assert!(!format!("{raw:?}").contains("hunter2"));
    }
}
