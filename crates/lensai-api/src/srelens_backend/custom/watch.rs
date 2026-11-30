//! A custom kind's instance list, kept current by polling the server's Table representation.
//!
//! Polling, not a watch: a Table carries the printer columns the server evaluates, and the
//! watch API does not return Tables for custom resources reliably. The list is re-read every
//! [`POLL`]; a rows report is therefore at most that old, and a failed read is reported as a
//! failure rather than leaving the previous rows on screen as current (rules A1, A2).
//!
//! When the server cannot give a Table (406, or an answer that is not one) the list falls back
//! to `Name`, `Namespace`, `Age` from object metadata and the scope names why (`Partial`).

use super::table::{TableProblem, parse_table};
use crate::backend::WatchSink;
use crate::srelens_backend::classify::query_error;
use crate::srelens_backend::kinds::common::time_of;
use crate::srelens_backend::kube_error::{CallError, call};
use lensai_core::{
    Cell, CrdKind, CustomList, KindRow, NamespaceScope, QueryError, QueryErrorKind, ResultScope,
    Target,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use srelens_kube::kube::api::{ApiResource, DynamicObject, ListParams};
use srelens_kube::kube::core::Request;
use srelens_kube::kube::{Api, Client};
use std::sync::Arc;
use std::time::Duration;

/// How often the list is re-read.
const POLL: Duration = Duration::from_secs(5);

/// The `Accept` value that asks for a Table.
const ACCEPT_TABLE: &str = "application/json;as=Table;v=v1;g=meta.k8s.io";

/// The list URL of a kind: `/apis/{group}/{version}/[namespaces/{ns}/]{plural}`.
pub(super) fn list_path(crd: &CrdKind, scope: &NamespaceScope) -> String {
    let base = if crd.group.is_empty() {
        format!("/api/{}", crd.version)
    } else {
        format!("/apis/{}/{}", crd.group, crd.version)
    };
    match (scope, crd.namespaced) {
        (NamespaceScope::One(ns), true) => format!("{base}/namespaces/{ns}/{}", crd.plural),
        (NamespaceScope::One(_) | NamespaceScope::All, _) => format!("{base}/{}", crd.plural),
    }
}

fn target_of(context: &lensai_core::ContextId, crd: &CrdKind, scope: &NamespaceScope) -> Target {
    Target {
        context: context.clone(),
        namespace: match (scope, crd.namespaced) {
            (NamespaceScope::One(ns), true) => Some(ns.clone()),
            (NamespaceScope::One(_) | NamespaceScope::All, _) => None,
        },
        kind: crd.kind.clone(),
        name: None,
    }
}

/// What one poll produced.
enum Poll {
    Table(CustomList),
    /// A usable fallback and why the Table was not used.
    Names(CustomList, String),
    Failed(QueryError, bool),
}

/// Why a table request failed.
enum Fetch {
    /// The request could not be built (nothing was sent).
    Build(String),
    /// The server or the transport failed.
    Call(CallError),
}

async fn fetch_table(client: &Client, path: &str) -> Result<String, Fetch> {
    let mut request = Request::new(path)
        .list(&ListParams::default())
        .map_err(|e| Fetch::Build(format!("the list request could not be built: {e}")))?;
    let value = ACCEPT_TABLE
        .parse()
        .map_err(|_| Fetch::Build("the Accept header is not valid".to_owned()))?;
    request.headers_mut().insert("accept", value);
    call(client.request_text(request))
        .await
        .map_err(Fetch::Call)
}

fn fallback_rows(objects: Vec<ObjectMeta>, namespaced: bool) -> Result<CustomList, String> {
    let mut rows = Vec::with_capacity(objects.len());
    for meta in objects {
        let name = meta.name.clone().unwrap_or_default();
        let created = time_of(meta.creation_timestamp.as_ref(), &name)?;
        let mut cells = vec![Cell::Text(name.clone())];
        let namespace = namespaced.then(|| meta.namespace.clone()).flatten();
        if namespaced {
            cells.push(namespace.clone().map_or(Cell::None, Cell::Text));
        }
        cells.push(created.map_or_else(
            || Cell::Unknown {
                reason: "no creation time".to_owned(),
            },
            Cell::Time,
        ));
        rows.push(KindRow {
            kind: None,
            name,
            namespace,
            created,
            cells,
        });
    }
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    let mut columns = vec!["Name".to_owned()];
    if namespaced {
        columns.push("Namespace".to_owned());
    }
    columns.push("Age".to_owned());
    Ok(CustomList { columns, rows })
}

async fn names_only(
    client: Client,
    crd: &CrdKind,
    scope: &NamespaceScope,
    why: String,
    target: &Target,
) -> Poll {
    let resource = ApiResource::from_gvk_with_plural(
        &srelens_kube::kube::api::GroupVersionKind::gvk(&crd.group, &crd.version, &crd.kind),
        &crd.plural,
    );
    let api: Api<DynamicObject> = match (scope, crd.namespaced) {
        (NamespaceScope::One(ns), true) => Api::namespaced_with(client, ns, &resource),
        (NamespaceScope::One(_) | NamespaceScope::All, _) => Api::all_with(client, &resource),
    };
    match call(api.list_metadata(&ListParams::default())).await {
        Ok(list) => {
            let metas = list.items.into_iter().map(|o| o.metadata).collect();
            match fallback_rows(metas, crd.namespaced) {
                Ok(rows) => Poll::Names(rows, why),
                Err(e) => Poll::Failed(
                    QueryError {
                        kind: QueryErrorKind::Other,
                        target: target.clone(),
                        message: e,
                    },
                    false,
                ),
            }
        }
        Err(error) => {
            let permanent = error.status_code() == Some(403);
            Poll::Failed(error.to_query_error(target), permanent)
        }
    }
}

async fn poll_once(
    client: &Client,
    crd: &CrdKind,
    scope: &NamespaceScope,
    target: &Target,
) -> Poll {
    let path = list_path(crd, scope);
    match fetch_table(client, &path).await {
        Ok(body) => match parse_table(&body, crd.namespaced) {
            Ok(list) => Poll::Table(list),
            Err(TableProblem::NotATable(why)) => {
                names_only(client.clone(), crd, scope, why, target).await
            }
            Err(TableProblem::Broken(why)) => Poll::Failed(
                QueryError {
                    kind: QueryErrorKind::Other,
                    target: target.clone(),
                    message: format!("the server's table could not be read exactly: {why}"),
                },
                false,
            ),
        },
        Err(Fetch::Build(message)) => Poll::Failed(
            QueryError {
                kind: QueryErrorKind::Other,
                target: target.clone(),
                message,
            },
            false,
        ),
        Err(Fetch::Call(error)) if error.status_code() == Some(406) => {
            let why = "the server does not serve tables for this kind".to_owned();
            names_only(client.clone(), crd, scope, why, target).await
        }
        Err(Fetch::Call(error)) => {
            let permanent = error.status_code() == Some(403);
            Poll::Failed(error.to_query_error(target), permanent)
        }
    }
}

/// Keeps `sink` current with the instances of `crd` until the sink is dropped or RBAC refuses.
pub(in crate::srelens_backend) fn watch_custom(
    cache: Arc<ClientCache>,
    context: lensai_core::ContextId,
    crd: CrdKind,
    scope: NamespaceScope,
    sink: WatchSink<CustomList>,
) -> crate::backend::BoxFuture {
    Box::pin(async move {
        let target = target_of(&context, &crd, &scope);
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(query_error(&target, &message));
                return;
            }
        };
        let mut delivered = false;
        loop {
            match poll_once(&client, &crd, &scope, &target).await {
                Poll::Table(list) => {
                    delivered = true;
                    sink.rows(vec![list], ResultScope::Complete);
                }
                Poll::Names(list, why) => {
                    delivered = true;
                    let missing = vec![format!("printer columns: {why}")];
                    sink.rows(vec![list], ResultScope::Partial { missing });
                }
                Poll::Failed(error, permanent) => {
                    // A transient failure after a good read only makes it stale (rule A2).
                    if delivered && !permanent {
                        sink.dropped();
                    } else {
                        sink.failed(error);
                    }
                    if permanent {
                        return;
                    }
                }
            }
            tokio::time::sleep(POLL).await;
        }
    })
}
