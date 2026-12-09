//! One-shot reads: a pod's detail and an object's YAML (rules A1, A9, D7).

use super::classify::query_error;
use super::kube_error::call;
use super::pod_detail::pod_detail;
use super::watches::row_failure;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use kubecortex_core::{
    ContextId, Freshness, ObjectRef, PodDetail, QueryError, QueryErrorKind, QueryResult,
    ResourceKind, ResultScope, Snapshot, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, Event, Namespace, Node, PersistentVolume, PersistentVolumeClaim, Pod, Service,
    ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::kube::core::{ApiResource, DynamicObject};
use kubecortex_kube::kube::{Api, Client};
use kubecortex_kube::manifest::{get_in_server_order, readable_manifest};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// A value read just now. `Api` replaces the freshness with the time the read finished
/// (rule A2); a backend does not decide it.
pub(super) fn read_value<T>(value: T) -> QueryResult<T> {
    read_scoped(value, ResultScope::Complete)
}

/// A value read just now that covers `scope` of what was asked.
pub(super) fn read_scoped<T>(value: T, scope: ResultScope) -> QueryResult<T> {
    QueryResult::Value(Snapshot {
        value,
        freshness: Freshness::Snapshot { at: UNIX_EPOCH },
        scope,
    })
}

pub(super) fn get_pod(
    cache: Arc<ClientCache>,
    context: &ContextId,
    namespace: &str,
    name: &str,
) -> BoxFuture<QueryResult<PodDetail>> {
    let target = Target {
        context: context.clone(),
        namespace: Some(namespace.to_owned()),
        kind: "Pod".to_owned(),
        name: Some(name.to_owned()),
    };
    let (context, namespace, name) = (context.0.clone(), namespace.to_owned(), name.to_owned());
    Box::pin(async move {
        let client = match cache.get(&context).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let api: Api<Pod> = Api::namespaced(client, &namespace);
        match call(api.get(&name)).await {
            Ok(pod) => match pod_detail(&pod) {
                Ok(detail) => read_value(detail),
                Err(e) => QueryResult::Error(row_failure(&target, &e)),
            },
            Err(error) => QueryResult::Error(error.to_query_error(&target)),
        }
    })
}

/// The API resource of a kind, for the kinds whose YAML this read serves. A `Secret` is `None`
/// for good, not because it is unwired: its YAML holds its values (rule D7), and they are read
/// only through the gated reveal.
pub(super) fn api_resource(kind: ResourceKind) -> Option<ApiResource> {
    match kind {
        ResourceKind::Pod => Some(ApiResource::erase::<Pod>(&())),
        ResourceKind::Namespace => Some(ApiResource::erase::<Namespace>(&())),
        ResourceKind::Event => Some(ApiResource::erase::<Event>(&())),
        ResourceKind::Deployment => Some(ApiResource::erase::<Deployment>(&())),
        ResourceKind::Node => Some(ApiResource::erase::<Node>(&())),
        ResourceKind::StatefulSet => Some(ApiResource::erase::<StatefulSet>(&())),
        ResourceKind::DaemonSet => Some(ApiResource::erase::<DaemonSet>(&())),
        ResourceKind::Job => Some(ApiResource::erase::<Job>(&())),
        ResourceKind::CronJob => Some(ApiResource::erase::<CronJob>(&())),
        ResourceKind::Service => Some(ApiResource::erase::<Service>(&())),
        ResourceKind::Ingress => Some(ApiResource::erase::<Ingress>(&())),
        ResourceKind::NetworkPolicy => Some(ApiResource::erase::<NetworkPolicy>(&())),
        ResourceKind::ConfigMap => Some(ApiResource::erase::<ConfigMap>(&())),
        ResourceKind::HorizontalPodAutoscaler => {
            Some(ApiResource::erase::<HorizontalPodAutoscaler>(&()))
        }
        ResourceKind::PersistentVolumeClaim => {
            Some(ApiResource::erase::<PersistentVolumeClaim>(&()))
        }
        ResourceKind::PersistentVolume => Some(ApiResource::erase::<PersistentVolume>(&())),
        ResourceKind::StorageClass => Some(ApiResource::erase::<StorageClass>(&())),
        ResourceKind::ServiceAccount => Some(ApiResource::erase::<ServiceAccount>(&())),
        ResourceKind::RoleBinding => Some(ApiResource::erase::<RoleBinding>(&())),
        ResourceKind::ClusterRoleBinding => Some(ApiResource::erase::<ClusterRoleBinding>(&())),
        ResourceKind::Secret => None,
    }
}

pub(super) fn dynamic_api(
    client: Client,
    target: &ObjectRef,
) -> Result<Api<DynamicObject>, Box<QueryError>> {
    let Some(resource) = api_resource(target.kind) else {
        let secret = target.kind == ResourceKind::Secret;
        return Err(Box::new(QueryError {
            // A Secret's YAML will never be read (rule D7); another kind may simply be missing.
            kind: if secret {
                QueryErrorKind::Unsupported
            } else {
                QueryErrorKind::Other
            },
            target: target_of(target),
            message: if secret {
                "A Secret's YAML holds its values, so it is never read or sent anywhere. Use Reveal values on the Secret to see one key at a time.".to_owned()
            } else {
                format!("reading {} is not available", target.kind)
            },
        }));
    };
    match (&target.namespace, target.kind.is_namespaced()) {
        (Some(namespace), true) => Ok(Api::namespaced_with(client, namespace, &resource)),
        (None, false) => Ok(Api::all_with(client, &resource)),
        (None, true) | (Some(_), false) => Err(Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of(target),
            message: format!(
                "{} {} {}",
                target.kind,
                target.name,
                if target.kind.is_namespaced() {
                    "needs a namespace"
                } else {
                    "is cluster-scoped and takes no namespace"
                }
            ),
        })),
    }
}

/// An object's YAML: `metadata.managedFields` removed and every other field kept (rule A9).
///
/// KubeCortex's `readable_manifest` does exactly that, and additionally moves `apiVersion` and
/// `kind` to the top as `kubectl get -o yaml` prints them; no field is dropped or changed. The
/// object comes from `get_in_server_order`, the raw map the server sent, because decoding into
/// a typed object would drop `metadata` keys this client's version does not know.
pub(super) fn yaml_text(object: serde_yaml::Mapping) -> Result<String, serde_yaml::Error> {
    serde_yaml::to_string(&readable_manifest(object))
}

pub(super) fn get_yaml(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
) -> BoxFuture<QueryResult<String>> {
    let target = target.clone();
    Box::pin(async move {
        let shown = target_of(&target);
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let api = match dynamic_api(client, &target) {
            Ok(api) => api,
            Err(error) => return QueryResult::Error(*error),
        };
        let object = match call(get_in_server_order(api, &target.name)).await {
            Ok(object) => object,
            Err(error) => return QueryResult::Error(error.to_query_error(&shown)),
        };
        match yaml_text(object) {
            Ok(text) => read_value(text),
            Err(_) => QueryResult::Error(QueryError {
                kind: QueryErrorKind::Other,
                target: shown,
                message: "the object could not be written as YAML".to_owned(),
            }),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;
    use kubecortex_kube::k8s_openapi::serde_json::{Value, json};

    // provenance of the fixture: derived from the Kubernetes API reference (Pod v1 and ObjectMeta
    // v1, https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/object-meta/),
    // read 2026-11-29: `metadata.managedFields` is server bookkeeping; every other key stays.
    // `futureField` and `metadata.example.com/unknown` stand for keys this client has never
    // heard of (rule A9). All names are fictional.
    fn object_json() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": {
                "name": "api-1",
                "namespace": "shop",
                "resourceVersion": "48213",
                "futureMetadataField": {"keep": [1, 2, 3]},
                "managedFields": [{"manager": "kubelet", "operation": "Update"}]
            },
            "spec": {"containers": [{"name": "c", "image": "registry.example.com/c:1"}]},
            "futureField": "kept",
            "status": {"phase": "Running"}
        })
    }

    fn mapping(value: &Value) -> serde_yaml::Mapping {
        serde_yaml::from_str(&value.to_string()).expect("fixture parses")
    }

    #[test]
    fn only_managed_fields_are_removed() {
        let text = yaml_text(mapping(&object_json())).expect("yaml");
        // Parse the output back and compare it with the input minus `managedFields`.
        let back: serde_yaml::Mapping = serde_yaml::from_str(&text).expect("output is yaml");
        let mut expected = object_json();
        expected["metadata"]
            .as_object_mut()
            .expect("metadata")
            .remove("managedFields");
        assert_eq!(back, mapping(&expected));
        assert!(!text.contains("managedFields"));
        assert!(text.contains("futureField"));
        assert!(text.contains("futureMetadataField"));
    }

    #[test]
    fn nothing_else_is_dropped_when_there_is_no_managed_fields() {
        // provenance: derived from rule A9: an object without the key comes back unchanged.
        let mut plain = object_json();
        plain["metadata"]
            .as_object_mut()
            .expect("metadata")
            .remove("managedFields");
        let back: serde_yaml::Mapping =
            serde_yaml::from_str(&yaml_text(mapping(&plain)).expect("yaml")).expect("yaml");
        assert_eq!(back, mapping(&plain));
    }

    #[test]
    fn api_version_and_kind_lead_the_document() {
        // provenance: `kubectl get -o yaml` prints apiVersion and kind first; KubeCortex's
        // `readable_manifest` documents the same order.
        let text = yaml_text(mapping(&object_json())).expect("yaml");
        assert!(text.starts_with("apiVersion: v1\nkind: Pod\n"), "{text}");
    }

    #[test]
    fn a_secret_has_no_api_resource_so_its_yaml_is_never_read() {
        // provenance: derived from rule D7: a Secret's YAML holds its values, so `get_yaml`
        // never serves one. (This test also listed StatefulSet and ClusterRoleBinding while
        // they were stubs; task P wires them, see `the_wave_4_kinds_have_their_api_resource`.)
        assert!(api_resource(ResourceKind::Secret).is_none());
    }

    #[test]
    fn the_wave_4_kinds_have_their_api_resource() {
        // provenance: derived from the Kubernetes API reference (group/version, kind, plural):
        // apps/v1 StatefulSet statefulsets and DaemonSet daemonsets; batch/v1 Job jobs and
        // CronJob cronjobs; v1 Service services, ConfigMap configmaps,
        // PersistentVolumeClaim persistentvolumeclaims, PersistentVolume persistentvolumes,
        // ServiceAccount serviceaccounts; networking.k8s.io/v1 Ingress ingresses and
        // NetworkPolicy networkpolicies; autoscaling/v2 HorizontalPodAutoscaler
        // horizontalpodautoscalers; storage.k8s.io/v1 StorageClass storageclasses;
        // rbac.authorization.k8s.io/v1 RoleBinding rolebindings, ClusterRoleBinding
        // clusterrolebindings.
        let want = [
            (ResourceKind::StatefulSet, "apps/v1", "statefulsets"),
            (ResourceKind::DaemonSet, "apps/v1", "daemonsets"),
            (ResourceKind::Job, "batch/v1", "jobs"),
            (ResourceKind::CronJob, "batch/v1", "cronjobs"),
            (ResourceKind::Service, "v1", "services"),
            (ResourceKind::Ingress, "networking.k8s.io/v1", "ingresses"),
            (
                ResourceKind::NetworkPolicy,
                "networking.k8s.io/v1",
                "networkpolicies",
            ),
            (ResourceKind::ConfigMap, "v1", "configmaps"),
            (
                ResourceKind::HorizontalPodAutoscaler,
                "autoscaling/v2",
                "horizontalpodautoscalers",
            ),
            (
                ResourceKind::PersistentVolumeClaim,
                "v1",
                "persistentvolumeclaims",
            ),
            (ResourceKind::PersistentVolume, "v1", "persistentvolumes"),
            (
                ResourceKind::StorageClass,
                "storage.k8s.io/v1",
                "storageclasses",
            ),
            (ResourceKind::ServiceAccount, "v1", "serviceaccounts"),
            (
                ResourceKind::RoleBinding,
                "rbac.authorization.k8s.io/v1",
                "rolebindings",
            ),
            (
                ResourceKind::ClusterRoleBinding,
                "rbac.authorization.k8s.io/v1",
                "clusterrolebindings",
            ),
        ];
        for (kind, api_version, plural) in want {
            let r = api_resource(kind).expect("a wired kind has an API resource");
            assert_eq!(r.api_version, api_version, "{kind}");
            assert_eq!(r.kind, kind.as_str(), "{kind}");
            assert_eq!(r.plural, plural, "{kind}");
        }
    }

    #[test]
    fn every_known_kind_has_its_api_resource() {
        // provenance: derived from the Kubernetes API reference: Pod, Namespace, Event and Node
        // are core/v1 kinds (plurals pods, namespaces, events, nodes); Deployment is apps/v1
        // (plural deployments).
        let triples: Vec<(String, String, String)> = [
            ResourceKind::Pod,
            ResourceKind::Namespace,
            ResourceKind::Event,
            ResourceKind::Deployment,
            ResourceKind::Node,
        ]
        .into_iter()
        .map(|k| {
            let r = api_resource(k).expect("a known kind has an API resource");
            (r.api_version, r.kind, r.plural)
        })
        .collect();
        assert_eq!(
            triples,
            [
                ("v1".to_owned(), "Pod".to_owned(), "pods".to_owned()),
                (
                    "v1".to_owned(),
                    "Namespace".to_owned(),
                    "namespaces".to_owned()
                ),
                ("v1".to_owned(), "Event".to_owned(), "events".to_owned()),
                (
                    "apps/v1".to_owned(),
                    "Deployment".to_owned(),
                    "deployments".to_owned()
                ),
                ("v1".to_owned(), "Node".to_owned(), "nodes".to_owned()),
            ]
        );
    }

    fn target(kind: ResourceKind, namespace: Option<&str>) -> ObjectRef {
        ObjectRef {
            context: ContextId("ctx-a".to_owned()),
            namespace: namespace.map(str::to_owned),
            kind,
            name: "x".to_owned(),
        }
    }

    #[tokio::test]
    async fn a_namespace_mismatch_is_refused_before_any_request() {
        // provenance: derived from the Kubernetes API reference scopes: Pod and Event are
        // namespaced, Namespace and Node are cluster-scoped (see `ResourceKind::is_namespaced`).
        let client = kubecortex_kube::kube::Client::try_from(kubecortex_kube::kube::Config::new(
            "https://10.0.0.1:6443".parse().expect("uri"),
        ))
        .expect("client");
        for t in [
            target(ResourceKind::Pod, None),
            target(ResourceKind::Event, None),
            target(ResourceKind::Namespace, Some("shop")),
            target(ResourceKind::Deployment, None),
            target(ResourceKind::Node, Some("shop")),
        ] {
            assert!(dynamic_api(client.clone(), &t).is_err(), "{t:?}");
        }
        for t in [
            target(ResourceKind::Pod, Some("shop")),
            target(ResourceKind::Namespace, None),
            target(ResourceKind::Deployment, Some("shop")),
            target(ResourceKind::Node, None),
        ] {
            assert!(dynamic_api(client.clone(), &t).is_ok(), "{t:?}");
        }
    }
}
