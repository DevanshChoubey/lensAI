//! Discovery and dynamic reads shared by the Gateway API and admission views (Wave 13, 13a).
//! kube is reached only through `kubecortex_kube::kube` (rule C2).

use super::kube_error::{CallError, call};
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::api::{ApiResource, DynamicObject, GroupVersionKind, ListParams};
use kubecortex_kube::kube::{Api, Client};
use std::collections::BTreeMap;

/// The versions each resource of `group` is served at, by plural name (subresources skipped).
/// A group the server does not serve is an empty map, never an error.
pub(super) async fn served_versions(
    client: &Client,
    group: &str,
) -> Result<BTreeMap<String, Vec<String>>, CallError> {
    let groups = call(client.list_api_groups()).await?;
    let mut served: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(found) = groups.groups.iter().find(|g| g.name == group) else {
        return Ok(served);
    };
    for version in &found.versions {
        let list =
            match call(client.list_api_group_resources(&format!("{group}/{}", version.version)))
                .await
            {
                Ok(list) => list,
                Err(e) if e.status_code() == Some(404) => continue,
                Err(e) => return Err(e),
            };
        for resource in list.resources.iter().filter(|r| !r.name.contains('/')) {
            served
                .entry(resource.name.clone())
                .or_default()
                .push(version.version.clone());
        }
    }
    Ok(served)
}

/// A dynamic API for one kind at one version, cluster-wide or in one namespace.
pub(super) fn dynamic_api(
    client: Client,
    (group, version, kind, plural): (&str, &str, &str, &str),
    namespace: Option<&str>,
) -> Api<DynamicObject> {
    let resource =
        ApiResource::from_gvk_with_plural(&GroupVersionKind::gvk(group, version, kind), plural);
    match namespace {
        Some(ns) => Api::namespaced_with(client, ns, &resource),
        None => Api::all_with(client, &resource),
    }
}

/// Lists every object of an API as JSON.
pub(super) async fn list_json(api: &Api<DynamicObject>) -> Result<Vec<Value>, ListFailure> {
    let list = call(api.list(&ListParams::default()))
        .await
        .map_err(ListFailure::Call)?;
    list.items
        .iter()
        .map(|o| serde_json::to_value(o).map_err(|e| ListFailure::Unreadable(e.to_string())))
        .collect()
}

/// Reads one object as JSON.
pub(super) async fn get_json(api: &Api<DynamicObject>, name: &str) -> Result<Value, ListFailure> {
    let object = call(api.get(name)).await.map_err(ListFailure::Call)?;
    serde_json::to_value(&object).map_err(|e| ListFailure::Unreadable(e.to_string()))
}

/// Why a read failed.
pub(super) enum ListFailure {
    /// The server or transport failed.
    Call(CallError),
    /// An answer could not be turned into JSON.
    Unreadable(String),
}
