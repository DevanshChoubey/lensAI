//! Admission reads (Wave 13, task 13a): which kinds are served, lists and details of webhook
//! configurations, admission policies and their bindings. All kinds are cluster-scoped. A kind
//! that is not served is `Unsupported` naming the group and kind looked for (rule A1); the
//! mutating policy is absent on Kubernetes 1.30.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

mod parse;
#[cfg(test)]
mod tests;

pub(in crate::srelens_backend) use parse::parse_object;

use super::classify::query_error;
use super::net_read::{ListFailure, dynamic_api, get_json, list_json, served_versions};
use super::reads::read_value;
use crate::backend::BoxFuture;
use lensai_core::{
    ADMISSION_GROUP, AdmissionDetail, AdmissionKind, AdmissionKindState, AdmissionRow, ContextId,
    KindServed, QueryError, QueryResult, Target,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::kube::Client;
use std::sync::Arc;

fn target(context: &ContextId, kind: &str, name: Option<&str>) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: kind.to_owned(),
        name: name.map(str::to_owned),
    }
}

fn failure(t: &Target, f: &ListFailure) -> QueryError {
    match f {
        ListFailure::Call(e) => e.to_query_error(t),
        ListFailure::Unreadable(m) => query_error(t, m),
    }
}

async fn states(client: &Client, t: &Target) -> Result<Vec<AdmissionKindState>, QueryError> {
    let served = served_versions(client, ADMISSION_GROUP)
        .await
        .map_err(|e| e.to_query_error(t))?;
    Ok(AdmissionKind::ALL
        .into_iter()
        .map(|kind| AdmissionKindState {
            kind,
            served: kind.served(served.get(kind.plural()).map_or(&[][..], Vec::as_slice)),
        })
        .collect())
}

/// Connects and resolves the version `kind` is read at, or the result that says why not.
async fn open<T>(
    cache: &ClientCache,
    context: &ContextId,
    t: &Target,
    kind: AdmissionKind,
) -> Result<(Client, String), QueryResult<T>> {
    let client = cache
        .get(&context.0)
        .await
        .map_err(|m| QueryResult::Error(query_error(t, &m)))?;
    let all = states(&client, t).await.map_err(QueryResult::Error)?;
    let served = all.into_iter().find(|s| s.kind == kind).map(|s| s.served);
    match served {
        Some(KindServed::Served { version }) => Ok((client, version)),
        Some(other) => Err(QueryResult::Unsupported {
            reason: other.unsupported_reason().unwrap_or_default(),
        }),
        None => Err(QueryResult::Unsupported {
            reason: format!("{} ({ADMISSION_GROUP}) is not served", kind.kind_name()),
        }),
    }
}

/// Which admission kinds the cluster serves.
pub(in crate::srelens_backend) fn presence(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<AdmissionKindState>>> {
    let context = context.clone();
    Box::pin(async move {
        let t = target(&context, "admission", None);
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(m) => return QueryResult::Error(query_error(&t, &m)),
        };
        match states(&client, &t).await {
            Ok(all) => read_value(all),
            Err(e) => QueryResult::Error(e),
        }
    })
}

/// Lists one kind, sorted by name.
pub(in crate::srelens_backend) fn list(
    cache: Arc<ClientCache>,
    context: &ContextId,
    kind: AdmissionKind,
) -> BoxFuture<QueryResult<Vec<AdmissionRow>>> {
    let context = context.clone();
    Box::pin(async move {
        let t = target(&context, kind.kind_name(), None);
        let (client, version) = match open(&cache, &context, &t, kind).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        let api = dynamic_api(
            client,
            (ADMISSION_GROUP, &version, kind.kind_name(), kind.plural()),
            None,
        );
        let values = match list_json(&api).await {
            Ok(v) => v,
            Err(f) => return QueryResult::Error(failure(&t, &f)),
        };
        let mut rows = Vec::new();
        for v in &values {
            match parse_object(kind, v) {
                Ok(d) => rows.push(d.row),
                Err(m) => return QueryResult::Error(query_error(&t, &m)),
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        read_value(rows)
    })
}

/// Reads one object with its detail.
pub(in crate::srelens_backend) fn detail(
    cache: Arc<ClientCache>,
    context: &ContextId,
    kind: AdmissionKind,
    name: &str,
) -> BoxFuture<QueryResult<AdmissionDetail>> {
    let context = context.clone();
    let name = name.to_owned();
    Box::pin(async move {
        let t = target(&context, kind.kind_name(), Some(&name));
        let (client, version) = match open(&cache, &context, &t, kind).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        let api = dynamic_api(
            client,
            (ADMISSION_GROUP, &version, kind.kind_name(), kind.plural()),
            None,
        );
        match get_json(&api, &name).await {
            Ok(v) => match parse_object(kind, &v) {
                Ok(d) => read_value(d),
                Err(m) => QueryResult::Error(query_error(&t, &m)),
            },
            Err(f) => QueryResult::Error(failure(&t, &f)),
        }
    })
}
