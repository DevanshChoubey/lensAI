//! Custom resource discovery: the kinds the cluster's CRDs define, grouped by API group, each
//! marked listable or forbidden by a `SelfSubjectAccessReview` (rule A1).
//!
//! The kinds come from the `CustomResourceDefinition` list, not from API discovery, because
//! discovery cannot tell a custom kind from a built-in or an aggregated one (`gateway.
//! networking.k8s.io` is custom while `metrics.k8s.io` is not, and both end in `.k8s.io`). A
//! user who may not list CRDs gets a `Forbidden` error for the whole discovery.

use crate::backend::BoxFuture;
use crate::kube_backend::access_review::{Verdict, review};
use crate::kube_backend::classify::query_error;
use crate::kube_backend::kube_error::call;
use crate::kube_backend::reads::read_scoped;
use futures::StreamExt;
use kubecortex_core::{
    Access, ApiGroupKinds, ContextId, CrdKind, QueryResult, ResultScope, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::{
    CustomResourceDefinition, CustomResourceDefinitionSpec,
};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client};
use std::collections::BTreeMap;
use std::sync::Arc;

/// How many access reviews run at once.
const REVIEW_CONCURRENCY: usize = 8;

/// The version to list a kind at: the storage version when it is served, otherwise the first
/// served version. `None` when no version is served (the kind cannot be listed at all).
pub(super) fn serving_version(spec: &CustomResourceDefinitionSpec) -> Option<&str> {
    let served = || spec.versions.iter().filter(|v| v.served);
    served()
        .find(|v| v.storage)
        .or_else(|| served().next())
        .map(|v| v.name.as_str())
}

/// A kind from a definition, before its access is known. `None` when no version is served.
pub(super) fn kind_of(crd: &CustomResourceDefinition) -> Option<CrdKind> {
    let spec = &crd.spec;
    let version = serving_version(spec)?;
    Some(CrdKind {
        group: spec.group.clone(),
        version: version.to_owned(),
        kind: spec.names.kind.clone(),
        plural: spec.names.plural.clone(),
        namespaced: spec.scope == "Namespaced",
        // Placeholder until the review answers; never returned as is.
        access: Access::Forbidden,
    })
}

/// Groups kinds by API group (sorted by group, then kind, rule A7).
pub(super) fn group_kinds(kinds: Vec<CrdKind>) -> Vec<ApiGroupKinds> {
    let mut groups: BTreeMap<String, Vec<CrdKind>> = BTreeMap::new();
    for kind in kinds {
        groups.entry(kind.group.clone()).or_default().push(kind);
    }
    groups
        .into_iter()
        .map(|(group, mut kinds)| {
            kinds.sort_by(|a, b| a.kind.cmp(&b.kind));
            ApiGroupKinds { group, kinds }
        })
        .collect()
}

/// The access the review's verdict means for a kind.
pub(super) fn access_of(verdict: &Verdict) -> Access {
    match verdict {
        Verdict::Allowed => Access::Listable,
        Verdict::Denied { .. } => Access::Forbidden,
    }
}

async fn check(client: Client, mut kind: CrdKind) -> Result<CrdKind, String> {
    let attributes = ResourceAttributes {
        verb: Some("list".to_owned()),
        group: Some(kind.group.clone()),
        resource: Some(kind.plural.clone()),
        ..Default::default()
    };
    match review(client, attributes).await {
        Ok(Ok(verdict)) => {
            kind.access = access_of(&verdict);
            Ok(kind)
        }
        Ok(Err(problem)) => Err(format!("{}.{}: {problem}", kind.plural, kind.group)),
        Err(failure) => Err(format!(
            "{}.{}: the access check failed ({})",
            kind.plural,
            kind.group,
            failure
                .status_code()
                .map_or_else(|| "no answer".to_owned(), |code| format!("HTTP {code}"))
        )),
    }
}

/// Lists the custom kinds of `context`.
pub(in crate::kube_backend) fn discover(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>> {
    let context = context.clone();
    Box::pin(async move {
        let target = Target {
            context: context.clone(),
            namespace: None,
            kind: "CustomResourceDefinition".to_owned(),
            name: None,
        };
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let api: Api<CustomResourceDefinition> = Api::all(client.clone());
        let crds = match call(api.list(&ListParams::default())).await {
            Ok(list) => list.items,
            Err(error) => return QueryResult::Error(error.to_query_error(&target)),
        };
        let seeds: Vec<CrdKind> = crds.iter().filter_map(kind_of).collect();
        let answers: Vec<Result<CrdKind, String>> = futures::stream::iter(seeds)
            .map(|kind| check(client.clone(), kind))
            .buffered(REVIEW_CONCURRENCY)
            .collect()
            .await;
        let mut kinds = Vec::new();
        let mut missing = Vec::new();
        for answer in answers {
            match answer {
                Ok(kind) => kinds.push(kind),
                Err(why) => missing.push(why),
            }
        }
        missing.sort();
        let scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        read_scoped(group_kinds(kinds), scope)
    })
}
