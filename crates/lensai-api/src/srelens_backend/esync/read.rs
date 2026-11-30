//! The read behind `esync_read`.

use crate::backend::BoxFuture;
use crate::srelens_backend::classify::query_error;
use crate::srelens_backend::custom::convert;
use crate::srelens_backend::kube_error::call;
use crate::srelens_backend::net_read::dynamic_api;
use crate::srelens_backend::operators::probe;
use crate::srelens_backend::reads::read_value;
use lensai_core::esync::{
    EsoKind, EsyncInputs, EsyncRead, GROUP, Listed, OwnerRef, PodSecretUses, SecretMeta,
    secret_uses,
};
use lensai_core::{
    ContextId, CustomObject, NamespaceScope, OperatorFamily, OperatorPresence, QueryResult, Target,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::k8s_openapi::api::core::v1::{Pod, Secret};
use srelens_kube::kube::api::ListParams;
use srelens_kube::kube::{Api, Client};
use std::sync::Arc;

fn target(context: &ContextId, namespace: Option<&str>, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: kind.to_owned(),
        name: None,
    }
}

fn namespace_of(scope: &NamespaceScope) -> Option<&str> {
    match scope {
        NamespaceScope::One(ns) => Some(ns.as_str()),
        NamespaceScope::All => None,
    }
}

/// One kind's objects, or why they could not be read (never an empty list for a failure).
async fn list_kind(
    client: &Client,
    context: &ContextId,
    scope: &NamespaceScope,
    version: &str,
    kind: EsoKind,
) -> Listed<Vec<CustomObject>> {
    let namespace = if kind.namespaced() {
        namespace_of(scope)
    } else {
        None
    };
    let shown = target(context, namespace, kind.kind_name());
    let api = dynamic_api(
        client.clone(),
        (GROUP, version, kind.kind_name(), kind.plural()),
        namespace,
    );
    let list = match call(api.list(&ListParams::default())).await {
        Ok(list) => list,
        Err(error) => {
            return Listed::Unavailable {
                reason: format!(
                    "{}: {}",
                    kind.kind_name(),
                    error.to_query_error(&shown).message
                ),
            };
        }
    };
    let mut out = Vec::new();
    for object in &list.items {
        match convert(object).1 {
            Ok(row) => out.push(row),
            Err(problem) => {
                return Listed::Unavailable {
                    reason: format!("{}: {}", kind.kind_name(), problem),
                };
            }
        }
    }
    Listed::Items(out)
}

/// Secrets by metadata only (`list_metadata`): the server sends no `data`.
async fn secret_metas(
    client: &Client,
    context: &ContextId,
    scope: &NamespaceScope,
) -> Listed<Vec<SecretMeta>> {
    let api: Api<Secret> = match namespace_of(scope) {
        Some(ns) => Api::namespaced(client.clone(), ns),
        None => Api::all(client.clone()),
    };
    let shown = target(context, namespace_of(scope), "Secret");
    match call(api.list_metadata(&ListParams::default())).await {
        Err(error) => Listed::Unavailable {
            reason: format!("Secret metadata: {}", error.to_query_error(&shown).message),
        },
        Ok(list) => Listed::Items(
            list.items
                .iter()
                .filter_map(|s| {
                    Some(SecretMeta {
                        namespace: s.metadata.namespace.clone()?,
                        name: s.metadata.name.clone()?,
                        owners: s
                            .metadata
                            .owner_references
                            .iter()
                            .flatten()
                            .map(|o| OwnerRef {
                                api_version: o.api_version.clone(),
                                kind: o.kind.clone(),
                                name: o.name.clone(),
                            })
                            .collect(),
                    })
                })
                .collect(),
        ),
    }
}

/// Pods reduced to the Secret names they use. The pod objects are dropped here.
async fn pod_uses(
    client: &Client,
    context: &ContextId,
    scope: &NamespaceScope,
) -> Listed<Vec<PodSecretUses>> {
    let api: Api<Pod> = match namespace_of(scope) {
        Some(ns) => Api::namespaced(client.clone(), ns),
        None => Api::all(client.clone()),
    };
    let shown = target(context, namespace_of(scope), "Pod");
    match call(api.list(&ListParams::default())).await {
        Err(error) => Listed::Unavailable {
            reason: format!("Pods: {}", error.to_query_error(&shown).message),
        },
        Ok(list) => Listed::Items(
            list.items
                .iter()
                .filter_map(|pod| {
                    secret_uses(&srelens_kube::k8s_openapi::serde_json::to_value(pod).ok()?)
                })
                .filter(|p| !p.uses.is_empty())
                .collect(),
        ),
    }
}

async fn read_all(
    client: Client,
    context: ContextId,
    scope: NamespaceScope,
) -> QueryResult<EsyncRead> {
    let first = target(&context, None, "CustomResourceDefinition");
    let presence = match probe(client.clone(), &context, OperatorFamily::ExternalSecrets).await {
        Ok(presence) => presence,
        Err(error) => return QueryResult::Error(error),
    };
    let served = match presence {
        OperatorPresence::Installed { served_versions } => served_versions,
        other @ (OperatorPresence::NotInstalled { .. }
        | OperatorPresence::NotReadable { .. }
        | OperatorPresence::UnsupportedVersion { .. }) => {
            return read_value(EsyncRead::Presence(other));
        }
    };
    let Some(version) = lensai_core::esync::EsoVersion::pick(&served) else {
        return QueryResult::Error(query_error(
            &first,
            "no served version of External Secrets is one the app reads",
        ));
    };
    let stores = list_kind(
        &client,
        &context,
        &scope,
        version.name(),
        EsoKind::SecretStore,
    )
    .await;
    let cluster_stores = list_kind(
        &client,
        &context,
        &scope,
        version.name(),
        EsoKind::ClusterSecretStore,
    )
    .await;
    let external_secrets = list_kind(
        &client,
        &context,
        &scope,
        version.name(),
        EsoKind::ExternalSecret,
    )
    .await;
    let cluster_external_secrets = list_kind(
        &client,
        &context,
        &scope,
        version.name(),
        EsoKind::ClusterExternalSecret,
    )
    .await;
    let secrets = secret_metas(&client, &context, &scope).await;
    let pods = pod_uses(&client, &context, &scope).await;
    read_value(EsyncRead::Inputs(Box::new(EsyncInputs::new(
        version,
        served,
        stores,
        cluster_stores,
        external_secrets,
        cluster_external_secrets,
        secrets,
        pods,
    ))))
}

/// `esync_read`.
pub(in crate::srelens_backend) fn read(
    cache: Arc<ClientCache>,
    context: &ContextId,
    scope: NamespaceScope,
) -> BoxFuture<QueryResult<EsyncRead>> {
    let context = context.clone();
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                return QueryResult::Error(query_error(
                    &target(&context, None, "CustomResourceDefinition"),
                    &message,
                ));
            }
        };
        read_all(client, context, scope).await
    })
}
