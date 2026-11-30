//! `ClusterBackend::watch_kind`: one watch per kind of the generic lists, with the two lists
//! whose cells need a second source (Services, Service accounts) joined (rules A1, A2, D4).

use super::access_rows::{BindingFacts, cluster_role_binding_facts, role_binding_facts};
use super::join::{AuxSource, feed, run_joined};
use super::network_rows::EndpointCounts;
use super::rows::{self, SliceCount};
use crate::backend::{BoxFuture, WatchSink};
use crate::srelens_backend::classify::query_error;
use crate::srelens_backend::convert::RowError;
use crate::srelens_backend::raw_watch::{Converted, Key, run};
use lensai_core::{ContextId, KindRow, NamespaceScope, ResourceKind, Target};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::k8s_openapi::NamespaceResourceScope;
use srelens_kube::k8s_openapi::api::apps::v1::{DaemonSet, StatefulSet};
use srelens_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use srelens_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use srelens_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Service, ServiceAccount,
};
use srelens_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use srelens_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use srelens_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use srelens_kube::k8s_openapi::api::storage::v1::StorageClass;
use srelens_kube::k8s_openapi::serde::de::DeserializeOwned;
use srelens_kube::kube::{Api, Client, Resource};
use std::fmt::Debug;
use std::sync::Arc;

/// The label that ties an `EndpointSlice` to its service (`EndpointSlice` v1 reference).
const SERVICE_NAME_LABEL: &str = "kubernetes.io/service-name";

fn namespaced<K>(client: Client, scope: &NamespaceScope) -> Api<K>
where
    K: Resource<DynamicType = (), Scope = NamespaceResourceScope>,
{
    match scope {
        NamespaceScope::All => Api::all(client),
        NamespaceScope::One(ns) => Api::namespaced(client, ns),
    }
}

/// Why a kind has no generic list.
fn not_a_list(kind: ResourceKind) -> String {
    format!("{kind} is not one of the generic lists")
}

/// Watches the objects of `kind` in `scope`. A kind outside the generic lists is reported
/// through the sink as unsupported.
pub(in crate::srelens_backend) fn watch_kind(
    cache: Arc<ClientCache>,
    context: ContextId,
    kind: ResourceKind,
    scope: NamespaceScope,
    sink: WatchSink<KindRow>,
) -> BoxFuture {
    let target = Target {
        context: context.clone(),
        namespace: match (&scope, kind.is_namespaced()) {
            (NamespaceScope::One(ns), true) => Some(ns.clone()),
            (NamespaceScope::One(_) | NamespaceScope::All, _) => None,
        },
        kind: kind.as_str().to_owned(),
        name: None,
    };
    Box::pin(async move {
        match kind {
            ResourceKind::Pod
            | ResourceKind::Namespace
            | ResourceKind::Event
            | ResourceKind::Deployment
            | ResourceKind::Node
            | ResourceKind::Secret => {
                sink.unsupported(not_a_list(kind));
                return;
            }
            ResourceKind::StatefulSet
            | ResourceKind::DaemonSet
            | ResourceKind::Job
            | ResourceKind::CronJob
            | ResourceKind::Service
            | ResourceKind::Ingress
            | ResourceKind::NetworkPolicy
            | ResourceKind::ConfigMap
            | ResourceKind::HorizontalPodAutoscaler
            | ResourceKind::PersistentVolumeClaim
            | ResourceKind::PersistentVolume
            | ResourceKind::StorageClass
            | ResourceKind::ServiceAccount
            | ResourceKind::RoleBinding
            | ResourceKind::ClusterRoleBinding => {}
        }
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(query_error(&target, &message));
                return;
            }
        };
        open(client, kind, scope, target, sink).await;
    })
}

async fn simple<K>(
    api: Api<K>,
    convert: fn(&K) -> Converted<KindRow>,
    target: Target,
    sink: WatchSink<KindRow>,
) where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug + Send + 'static,
{
    run(api, convert, target, sink).await;
}

async fn open(
    client: Client,
    kind: ResourceKind,
    scope: NamespaceScope,
    target: Target,
    sink: WatchSink<KindRow>,
) {
    match kind {
        ResourceKind::StatefulSet => {
            simple(
                namespaced::<StatefulSet>(client, &scope),
                rows::stateful_set,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::DaemonSet => {
            simple(
                namespaced::<DaemonSet>(client, &scope),
                rows::daemon_set,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::Job => {
            simple(namespaced::<Job>(client, &scope), rows::job, target, sink).await;
        }
        ResourceKind::CronJob => {
            simple(
                namespaced::<CronJob>(client, &scope),
                rows::cron_job,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::Ingress => {
            simple(
                namespaced::<Ingress>(client, &scope),
                rows::ingress,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::NetworkPolicy => {
            simple(
                namespaced::<NetworkPolicy>(client, &scope),
                rows::network_policy,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::ConfigMap => {
            simple(
                namespaced::<ConfigMap>(client, &scope),
                rows::config_map,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::Service => watch_services(client, &scope, target, sink).await,
        ResourceKind::ServiceAccount => watch_service_accounts(client, &scope, target, sink).await,
        ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::RoleBinding
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ClusterRoleBinding => open_rest(client, kind, scope, target, sink).await,
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::Secret => sink.unsupported(not_a_list(kind)),
    }
}

/// The kinds of `open` that need no join: autoscalers, storage and bindings.
async fn open_rest(
    client: Client,
    kind: ResourceKind,
    scope: NamespaceScope,
    target: Target,
    sink: WatchSink<KindRow>,
) {
    match kind {
        ResourceKind::HorizontalPodAutoscaler => {
            simple(
                namespaced::<HorizontalPodAutoscaler>(client, &scope),
                rows::hpa,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::PersistentVolumeClaim => {
            simple(
                namespaced::<PersistentVolumeClaim>(client, &scope),
                rows::pvc,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::RoleBinding => {
            simple(
                namespaced::<RoleBinding>(client, &scope),
                rows::role_binding,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::PersistentVolume => {
            simple(Api::<PersistentVolume>::all(client), rows::pv, target, sink).await;
        }
        ResourceKind::StorageClass => {
            simple(
                Api::<StorageClass>::all(client),
                rows::storage_class,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::ClusterRoleBinding => {
            simple(
                Api::<ClusterRoleBinding>::all(client),
                rows::cluster_role_binding,
                target,
                sink,
            )
            .await;
        }
        ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Service
        | ResourceKind::ServiceAccount
        | ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::Secret => sink.unsupported(not_a_list(kind)),
    }
}

/// A service's key. Services and their slices are keyed by namespace and name.
fn service_key(o: &Service) -> Converted<Service> {
    let key: Key = (
        o.metadata.namespace.clone().unwrap_or_default(),
        o.metadata.name.clone().unwrap_or_default(),
    );
    (key, Ok(o.clone()))
}

fn service_account_key(o: &ServiceAccount) -> Converted<ServiceAccount> {
    let key: Key = (
        o.metadata.namespace.clone().unwrap_or_default(),
        o.metadata.name.clone().unwrap_or_default(),
    );
    (key, Ok(o.clone()))
}

/// The endpoints of a slice: every entry of `endpoints` is one endpoint, ready unless its
/// `ready` condition is false (an absent condition "should be interpreted as true", `EndpointSlice`
/// v1 reference, `EndpointConditions.ready`).
pub(in crate::srelens_backend) fn slice_counts(
    slice: &EndpointSlice,
) -> Result<EndpointCounts, String> {
    let total = u32::try_from(slice.endpoints.len())
        .map_err(|_| "a slice has more endpoints than fit a count".to_owned())?;
    let not_ready = slice
        .endpoints
        .iter()
        .filter(|e| e.conditions.as_ref().and_then(|c| c.ready) == Some(false))
        .count();
    let not_ready = u32::try_from(not_ready).map_err(|_| "too many endpoints".to_owned())?;
    Ok(EndpointCounts {
        ready: total.saturating_sub(not_ready),
        total,
    })
}

fn slice_key(slice: &EndpointSlice) -> Converted<SliceCount> {
    let namespace = slice.metadata.namespace.clone().unwrap_or_default();
    let name = slice.metadata.name.clone().unwrap_or_default();
    let service = slice
        .metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(SERVICE_NAME_LABEL))
        .cloned()
        .unwrap_or_default();
    let row = slice_counts(slice)
        .map(|counts| SliceCount {
            namespace: namespace.clone(),
            service,
            counts,
        })
        .map_err(|problem| RowError {
            kind: "EndpointSlice",
            name: format!("{namespace}/{name}"),
            problem,
        });
    ((namespace, name), row)
}

fn binding_key(o: &RoleBinding) -> Converted<BindingFacts> {
    let key: Key = (
        o.metadata.namespace.clone().unwrap_or_default(),
        o.metadata.name.clone().unwrap_or_default(),
    );
    (key, Ok(role_binding_facts(o)))
}

fn cluster_binding_key(o: &ClusterRoleBinding) -> Converted<BindingFacts> {
    let key: Key = (String::new(), o.metadata.name.clone().unwrap_or_default());
    (key, Ok(cluster_role_binding_facts(o)))
}

async fn watch_services(
    client: Client,
    scope: &NamespaceScope,
    target: Target,
    sink: WatchSink<KindRow>,
) {
    let primary = feed(namespaced::<Service>(client.clone(), scope), service_key);
    let slices = AuxSource {
        name: "EndpointSlices",
        feed: feed(namespaced::<EndpointSlice>(client, scope), slice_key),
    };
    run_joined(primary, vec![slices], rows::service_rows, target, sink).await;
}

async fn watch_service_accounts(
    client: Client,
    scope: &NamespaceScope,
    target: Target,
    sink: WatchSink<KindRow>,
) {
    let primary = feed(
        namespaced::<ServiceAccount>(client.clone(), scope),
        service_account_key,
    );
    // A binding anywhere in the cluster can name a service account of this namespace, so the
    // bindings are read cluster-wide whatever the screen's scope.
    let bindings = AuxSource {
        name: "RoleBindings",
        feed: feed(Api::<RoleBinding>::all(client.clone()), binding_key),
    };
    let cluster_bindings = AuxSource {
        name: "ClusterRoleBindings",
        feed: feed(Api::<ClusterRoleBinding>::all(client), cluster_binding_key),
    };
    run_joined(
        primary,
        vec![bindings, cluster_bindings],
        rows::service_account_rows,
        target,
        sink,
    )
    .await;
}
