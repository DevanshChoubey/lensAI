//! Gateway API reads (Wave 13, task 13a): which kinds are served, lists, details and a
//! Service's routes. Every answer is a value, `Unsupported` naming the group and kind looked
//! for, or a typed error (rule A1).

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
use super::reads::{read_scoped, read_value};
use crate::backend::BoxFuture;
use lensai_core::{
    ContextId, GATEWAY_GROUP, GatewayDetail, GatewayKind, GatewayKindState, GatewayRow, KindServed,
    NamespaceScope, QueryError, QueryResult, ResultScope, ServiceRoute, Target, service_routes,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::kube::Client;
use std::sync::Arc;

fn target(context: &ContextId, namespace: Option<&str>, kind: &str, name: Option<&str>) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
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

/// Resolves how each Gateway API kind is served.
async fn states(client: &Client, t: &Target) -> Result<Vec<GatewayKindState>, QueryError> {
    let served = served_versions(client, GATEWAY_GROUP)
        .await
        .map_err(|e| e.to_query_error(t))?;
    Ok(GatewayKind::ALL
        .into_iter()
        .map(|kind| GatewayKindState {
            kind,
            served: kind.served(served.get(kind.plural()).map_or(&[][..], Vec::as_slice)),
        })
        .collect())
}

/// The version to read `kind` at, or the `Unsupported` result that says why not.
async fn version_of<T>(
    client: &Client,
    t: &Target,
    kind: GatewayKind,
) -> Result<String, QueryResult<T>> {
    let all = states(client, t).await.map_err(QueryResult::Error)?;
    let served = all
        .into_iter()
        .find(|s| s.kind == kind)
        .map(|s| s.served)
        .unwrap_or(KindServed::NotInstalled {
            group: GATEWAY_GROUP.to_owned(),
            kind: kind.kind_name().to_owned(),
        });
    match served {
        KindServed::Served { version } => Ok(version),
        not_served @ (KindServed::NotInstalled { .. } | KindServed::UnsupportedVersion { .. }) => {
            Err(QueryResult::Unsupported {
                reason: not_served.unsupported_reason().unwrap_or_default(),
            })
        }
    }
}

async fn client_for(
    cache: &ClientCache,
    context: &ContextId,
    t: &Target,
) -> Result<Client, QueryResult<()>> {
    cache
        .get(&context.0)
        .await
        .map_err(|m| QueryResult::Error(query_error(t, &m)))
}

fn retype<T>(r: QueryResult<()>) -> QueryResult<T> {
    match r {
        QueryResult::Error(e) => QueryResult::Error(e),
        QueryResult::Unsupported { reason } => QueryResult::Unsupported { reason },
        QueryResult::Value(_) => QueryResult::Unsupported {
            reason: "internal: a value cannot be retyped".to_owned(),
        },
    }
}

/// Which Gateway API kinds the cluster serves.
pub(in crate::srelens_backend) fn presence(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<GatewayKindState>>> {
    let context = context.clone();
    Box::pin(async move {
        let t = target(&context, None, "Gateway API", None);
        let client = match client_for(&cache, &context, &t).await {
            Ok(c) => c,
            Err(r) => return retype(r),
        };
        match states(&client, &t).await {
            Ok(all) => read_value(all),
            Err(e) => QueryResult::Error(e),
        }
    })
}

async fn list_details(
    client: &Client,
    t: &Target,
    kind: GatewayKind,
    version: &str,
    namespace: Option<&str>,
) -> Result<Vec<GatewayDetail>, QueryError> {
    let api = dynamic_api(
        client.clone(),
        (GATEWAY_GROUP, version, kind.kind_name(), kind.plural()),
        namespace.filter(|_| kind.namespaced()),
    );
    let values = list_json(&api).await.map_err(|f| failure(t, &f))?;
    let mut out = Vec::new();
    for v in &values {
        out.push(
            parse_object(kind, v)
                .map_err(|m| query_error(t, &format!("{}: {m}", kind.kind_name())))?,
        );
    }
    out.sort_by(|a, b| (&a.row.namespace, &a.row.name).cmp(&(&b.row.namespace, &b.row.name)));
    Ok(out)
}

/// Lists one kind, sorted by namespace then name.
pub(in crate::srelens_backend) fn list(
    cache: Arc<ClientCache>,
    context: &ContextId,
    kind: GatewayKind,
    scope: NamespaceScope,
) -> BoxFuture<QueryResult<Vec<GatewayRow>>> {
    let context = context.clone();
    Box::pin(async move {
        let ns = match &scope {
            NamespaceScope::One(n) => Some(n.clone()),
            NamespaceScope::All => None,
        };
        let t = target(&context, ns.as_deref(), kind.kind_name(), None);
        let client = match client_for(&cache, &context, &t).await {
            Ok(c) => c,
            Err(r) => return retype(r),
        };
        let version = match version_of(&client, &t, kind).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        match list_details(&client, &t, kind, &version, ns.as_deref()).await {
            Ok(d) => read_value(d.into_iter().map(|d| d.row).collect()),
            Err(e) => QueryResult::Error(e),
        }
    })
}

/// Reads one object with its detail.
pub(in crate::srelens_backend) fn detail(
    cache: Arc<ClientCache>,
    context: &ContextId,
    kind: GatewayKind,
    namespace: Option<&str>,
    name: &str,
) -> BoxFuture<QueryResult<GatewayDetail>> {
    let context = context.clone();
    let namespace = namespace.map(str::to_owned);
    let name = name.to_owned();
    Box::pin(async move {
        let t = target(
            &context,
            namespace.as_deref(),
            kind.kind_name(),
            Some(&name),
        );
        let client = match client_for(&cache, &context, &t).await {
            Ok(c) => c,
            Err(r) => return retype(r),
        };
        let version = match version_of(&client, &t, kind).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        let api = dynamic_api(
            client,
            (GATEWAY_GROUP, &version, kind.kind_name(), kind.plural()),
            namespace.as_deref().filter(|_| kind.namespaced()),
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

/// The routes that send traffic to a Service, from every served route kind's `backendRefs`
/// (all namespaces, because a route elsewhere may refer to the Service through a grant) and
/// the `ReferenceGrant`s. A route kind that cannot be listed makes the answer `Partial` and
/// is named; a cluster serving no route kind is `Unsupported`.
pub(in crate::srelens_backend) fn routes_of_service(
    cache: Arc<ClientCache>,
    context: &ContextId,
    namespace: &str,
    name: &str,
) -> BoxFuture<QueryResult<Vec<ServiceRoute>>> {
    let context = context.clone();
    let namespace = namespace.to_owned();
    let name = name.to_owned();
    Box::pin(async move {
        let t = target(&context, Some(&namespace), "Service", Some(&name));
        let client = match client_for(&cache, &context, &t).await {
            Ok(c) => c,
            Err(r) => return retype(r),
        };
        let all = match states(&client, &t).await {
            Ok(a) => a,
            Err(e) => return QueryResult::Error(e),
        };
        let mut routes = Vec::new();
        let mut grants = Vec::new();
        let mut missing = Vec::new();
        let mut any_route_kind = false;
        for state in &all {
            let kind = state.kind;
            let wanted = kind.is_route() || kind == GatewayKind::ReferenceGrant;
            let Some(version) = state.served.version().filter(|_| wanted) else {
                if wanted && !matches!(state.served, KindServed::NotInstalled { .. }) {
                    missing.push(format!(
                        "{}: {}",
                        kind.kind_name(),
                        state.served.unsupported_reason().unwrap_or_default()
                    ));
                }
                continue;
            };
            any_route_kind |= kind.is_route();
            match list_details(&client, &t, kind, version, None).await {
                Ok(d) if kind.is_route() => routes.extend(d),
                Ok(d) => grants.extend(d),
                Err(e) => missing.push(format!("{}: {}", kind.kind_name(), e.message)),
            }
        }
        if !any_route_kind && missing.is_empty() {
            return QueryResult::Unsupported {
                reason: format!(
                    "no Gateway API route kind ({GATEWAY_GROUP}) is served by this cluster"
                ),
            };
        }
        let found = service_routes(&namespace, &name, &routes, &grants);
        let scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        read_scoped(found, scope)
    })
}
