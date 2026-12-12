//! Secrets: the list and the detail read names and sizes only; the reveal is a separate gated
//! read (rule D7: a value never appears in a row, a detail, a log line, an error or a `Debug`).

mod compare;
mod meta;
mod reveal;

use super::classify::query_error;
use super::kube_error::call;
use super::raw_watch::run;
use super::reads::read_value;
use crate::actions::target_of;
use crate::backend::{BoxFuture, WatchSink};
use kubecortex_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ReadScope, SecretRow, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::kube::Api;
use meta::{SecretMeta, convert, secret_row};
use std::sync::Arc;

pub(in crate::kube_backend) use compare::{compare_secrets, secret_rows};
pub(in crate::kube_backend) use reveal::{prepare_reveal, reveal_secret_key};

/// Watches secrets in `scope`. Rows hold key names and sizes, never values.
pub(super) fn watch_secrets(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
    sink: WatchSink<SecretRow>,
) -> BoxFuture {
    let (namespace, shown) = match scope {
        ReadScope::All => (None, None),
        ReadScope::One(ns) => (Some(ns.clone()), Some(ns)),
    };
    let target = Target {
        context: context.clone(),
        namespace: shown,
        kind: "Secret".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(query_error(&target, &message));
                return;
            }
        };
        let api: Api<SecretMeta> = match namespace {
            Some(ns) => Api::namespaced(client, &ns),
            None => Api::all(client),
        };
        run(api, convert, target, sink).await;
    })
}

pub(super) fn not_namespaced(target: &ObjectRef) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: format!("Secret {} needs a namespace", target.name),
    }
}

/// Reads one secret's names and sizes.
pub(super) fn get_secret(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
) -> BoxFuture<QueryResult<SecretRow>> {
    let target = target.clone();
    Box::pin(async move {
        let shown = target_of(&target);
        let Some(namespace) = target.namespace.as_deref() else {
            return QueryResult::Error(not_namespaced(&target));
        };
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let api: Api<SecretMeta> = Api::namespaced(client, namespace);
        match call(api.get(&target.name)).await {
            Ok(secret) => match secret_row(&secret) {
                Ok(row) => read_value(row),
                Err(problem) => QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target: shown,
                    message: format!("Secret {}: {problem}", target.name),
                }),
            },
            Err(error) => QueryResult::Error(error.to_query_error(&shown)),
        }
    })
}

#[cfg(test)]
mod tests;
