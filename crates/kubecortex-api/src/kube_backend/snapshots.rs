//! The read behind the History recorder (Wave 37): full objects of the recorded kinds, listed
//! page by page, and the Warning events. Secrets are never listed. A kind that cannot be listed is
//! named, and the rest are still returned (rule A1).

use super::kube_error::call;
use super::reads::api_resource;
use super::references::failure;
use crate::backend::BoxFuture;
use futures::future::join_all;
use kubecortex_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ReadScope, ResourceKind,
    ResultScope, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::DynamicObject;
use kubecortex_kube::kube::{Api, Client};
use serde_json::Value;
use std::sync::Arc;

use crate::changes_log::RECORDED_KINDS as RECORDED;

async fn list_kind(
    client: Client,
    context: ContextId,
    kind: ResourceKind,
    scope: ReadScope,
    params: ListParams,
) -> Result<Vec<(ObjectRef, Value)>, String> {
    let Some(resource) = api_resource(kind) else {
        return Err(format!("{kind}: not readable"));
    };
    let api: Api<DynamicObject> = match &scope {
        ReadScope::One(ns) => Api::namespaced_with(client, ns, &resource),
        ReadScope::All => Api::all_with(client, &resource),
    };
    let mut out = Vec::new();
    let mut page = params.clone().limit(500);
    loop {
        let found = call(api.list(&page))
            .await
            .map_err(|e| failure(&e, &kind.to_string(), &scope))?;
        let next = found.metadata.continue_.clone().filter(|t| !t.is_empty());
        for item in found.items {
            let Some(name) = item.metadata.name.clone() else {
                continue;
            };
            let namespace = item.metadata.namespace.clone();
            if let Ok(value) = serde_json::to_value(&item) {
                out.push((
                    ObjectRef {
                        context: context.clone(),
                        namespace,
                        kind,
                        name,
                    },
                    value,
                ));
            }
        }
        match next {
            Some(t) => page = params.clone().limit(500).continue_token(&t),
            None => return Ok(out),
        }
    }
}

/// The full objects of [`RECORDED`] and the Warning events.
pub(super) fn object_snapshots(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<(ObjectRef, Value)>>> {
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(message) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target: Target {
                        context,
                        namespace: None,
                        kind: "objects".to_owned(),
                        name: None,
                    },
                    message,
                });
            }
        };
        let mut asks: Vec<_> = RECORDED
            .iter()
            .map(|k| {
                list_kind(
                    client.clone(),
                    context.clone(),
                    *k,
                    scope.clone(),
                    ListParams::default(),
                )
            })
            .collect();
        asks.push(list_kind(
            client.clone(),
            context.clone(),
            ResourceKind::Event,
            scope.clone(),
            ListParams::default().fields("type=Warning"),
        ));
        let tried = asks.len();
        let (mut rows, mut failed) = (Vec::new(), Vec::new());
        for r in join_all(asks).await {
            match r {
                Ok(found) => rows.extend(found),
                Err(why) => failed.push(why),
            }
        }
        if failed.len() == tried {
            return QueryResult::Unsupported {
                reason: format!("nothing could be listed ({})", failed.join("; ")),
            };
        }
        failed.sort();
        let scope = if failed.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing: failed }
        };
        super::reads::read_scoped(rows, scope)
    })
}

#[cfg(test)]
mod tests;
