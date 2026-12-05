//! An object of a custom kind (Wave 25): its labels, annotations, conditions, owner and own facts.
//! Its `spec` and the rest of its `status` are not shown: a custom kind may keep a password there,
//! and nothing in its schema says so (rule D7).

use super::pods::conditions;
use super::{identity, obj, user_pairs};
use crate::kube_backend::details::text::{SectionExt, pairs};
use crate::kube_backend::kube_error::{CallError, call};
use kubecortex_core::{CustomRef, ObjectDetails, QueryError, QueryErrorKind, QueryResult, Target};
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::core::{ApiResource, DynamicObject, GroupVersionKind};
use kubecortex_kube::kube::{Api, Client};

/// A custom object as a pane's sections.
pub(crate) fn build(of: &CustomRef, object: &Value) -> ObjectDetails {
    let meta = obj(object, "metadata");
    let mut not_set = Vec::new();
    let labels = user_pairs("Labels", pairs(obj(meta, "labels"), false));
    let annotations = user_pairs("Annotations", pairs(obj(meta, "annotations"), false));
    let conditions = conditions(obj(object, "status"));
    let mut sections = Vec::new();
    for (section, title) in [
        (labels.map(SectionExt::opened), "labels"),
        (conditions, "conditions"),
        (annotations, "annotations"),
    ] {
        match section {
            Some(section) => sections.push(section),
            None => not_set.push(title.to_owned()),
        }
    }
    sections.push(identity((&of.context, of.namespace.as_ref()), meta));
    if super::items(meta, "finalizers").is_empty() {
        not_set.push("finalizers".to_owned());
    }
    ObjectDetails { sections, not_set }
}

/// What a message about the object names.
pub(crate) fn target(of: &CustomRef) -> Target {
    Target {
        context: of.context.clone(),
        namespace: of.namespace.clone(),
        kind: of.kind.clone(),
        name: Some(of.name.clone()),
    }
}

/// Reads the object and builds its details.
pub(super) async fn read(client: Client, of: &CustomRef) -> QueryResult<ObjectDetails> {
    let failed = |e: &CallError| QueryResult::Error(e.to_query_error(&target(of)));
    let resource = match served(&client, of).await {
        Ok(Some(resource)) => resource,
        Ok(None) => {
            return QueryResult::Unsupported {
                reason: format!("this cluster does not serve {} in {}", of.kind, of.group),
            };
        }
        Err(error) => return failed(&error),
    };
    let api: Api<DynamicObject> = match &of.namespace {
        Some(ns) => Api::namespaced_with(client, ns, &resource),
        None => Api::all_with(client, &resource),
    };
    let found = match call(api.get(&of.name)).await {
        Ok(found) => found,
        Err(error) => return failed(&error),
    };
    match serde_json::to_value(found) {
        Ok(object) => crate::kube_backend::reads::read_value(build(of, &object)),
        Err(_) => QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(of),
            message: "the object could not be read as JSON".to_owned(),
        }),
    }
}

/// The version and plural the server has for the kind, its preferred version first.
async fn served(client: &Client, of: &CustomRef) -> Result<Option<ApiResource>, CallError> {
    let groups = call(client.list_api_groups()).await?;
    let Some(group) = groups.groups.into_iter().find(|g| g.name == of.group) else {
        return Ok(None);
    };
    let mut versions = group.versions;
    let first = group.preferred_version.map(|v| v.version);
    versions.sort_by_key(|v| Some(&v.version) != first.as_ref());
    for version in versions {
        let kinds = call(client.list_api_group_resources(&version.group_version)).await?;
        let found = kinds
            .resources
            .into_iter()
            .find(|r| r.kind == of.kind && !r.name.contains('/'));
        if let Some(found) = found {
            let gvk = GroupVersionKind::gvk(&of.group, &version.version, &of.kind);
            return Ok(Some(ApiResource::from_gvk_with_plural(&gvk, &found.name)));
        }
    }
    Ok(None)
}
