//! The fixture's Wave 13 (13a) reads: Gateway API and admission. Fictional (rule E7): the
//! `payments` and `checkout` namespaces of `staging-eu`, hostnames under `example.com`.

use super::fixture_epoch;
use crate::backend::BoxFuture;
use kubecortex_core::{
    AdmissionDetail, AdmissionKind, AdmissionKindState, AdmissionRow, ContextId, GatewayDetail,
    GatewayKind, GatewayKindState, GatewayRow, KindServed, QueryError, QueryErrorKind, QueryResult,
    ReadScope, ResultScope, ServiceRoute, Snapshot, Target, service_routes,
};

/// The seven Wave 13 trait methods of the fixture backend, kept here so `fixture_backend.rs`
/// stays small. Invoked inside `impl ClusterBackend for FixtureBackend`.
macro_rules! net_backend_methods {
    () => {
        fn gateway_kinds(
            &self,
            context: &kubecortex_core::ContextId,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<Vec<kubecortex_core::GatewayKindState>>> {
            net::ready(self.net_of(context, "Gateway API", |n| n.gateway_kinds()))
        }

        fn list_gateway(
            &self,
            context: &kubecortex_core::ContextId,
            kind: kubecortex_core::GatewayKind,
            scope: kubecortex_core::ReadScope,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<Vec<kubecortex_core::GatewayRow>>> {
            net::ready(self.net_of(context, kind.kind_name(), |n| n.list_gateway(kind, &scope)))
        }

        fn get_gateway(
            &self,
            context: &kubecortex_core::ContextId,
            kind: kubecortex_core::GatewayKind,
            namespace: Option<&str>,
            name: &str,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::GatewayDetail>> {
            net::ready(self.net_of(context, kind.kind_name(), |n| {
                n.get_gateway(context, kind, namespace, name)
            }))
        }

        fn service_routes(
            &self,
            context: &kubecortex_core::ContextId,
            namespace: &str,
            name: &str,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<Vec<kubecortex_core::ServiceRoute>>> {
            net::ready(self.net_of(context, "Service", |n| n.service_routes(namespace, name)))
        }

        fn admission_kinds(
            &self,
            context: &kubecortex_core::ContextId,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<Vec<kubecortex_core::AdmissionKindState>>>
        {
            net::ready(self.net_of(context, "admission", |n| n.admission_kinds()))
        }

        fn list_admission(
            &self,
            context: &kubecortex_core::ContextId,
            kind: kubecortex_core::AdmissionKind,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<Vec<kubecortex_core::AdmissionRow>>> {
            net::ready(self.net_of(context, kind.kind_name(), |n| n.list_admission(kind)))
        }

        fn get_admission(
            &self,
            context: &kubecortex_core::ContextId,
            kind: kubecortex_core::AdmissionKind,
            name: &str,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::AdmissionDetail>> {
            net::ready(self.net_of(context, kind.kind_name(), |n| {
                n.get_admission(context, kind, name)
            }))
        }
    };
}

/// What one context shows for the Gateway API and admission views.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetScenario {
    /// Which Gateway API kinds are served; `None` is unsupported (no script).
    pub gateway_kinds: Option<Vec<GatewayKindState>>,
    /// Every Gateway API object the cluster holds.
    pub gateway: Vec<GatewayDetail>,
    /// Which admission kinds are served; `None` is unsupported (no script).
    pub admission_kinds: Option<Vec<AdmissionKindState>>,
    /// Every admission object the cluster holds.
    pub admission: Vec<AdmissionDetail>,
}

fn snapshot<T>(value: T) -> QueryResult<T> {
    QueryResult::Value(Snapshot {
        value,
        freshness: kubecortex_core::Freshness::Snapshot {
            at: fixture_epoch(),
        },
        scope: ResultScope::Complete,
    })
}

fn unsupported<T>(reason: &str) -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: reason.to_owned(),
    }
}

/// A read of an object the fixture does not hold: an error, as the real API server answers 404.
fn not_found<T>(
    context: &ContextId,
    namespace: Option<&str>,
    kind: &str,
    name: &str,
) -> QueryResult<T> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Other,
        message: format!("{kind} {name} was not found"),
        target: Target {
            context: context.clone(),
            namespace: namespace.map(str::to_owned),
            kind: kind.to_owned(),
            name: Some(name.to_owned()),
        },
    })
}

fn served(kind: GatewayKind, state: Option<&[GatewayKindState]>) -> Result<(), String> {
    let found = state.and_then(|all| all.iter().find(|s| s.kind == kind));
    match found.map(|s| &s.served) {
        Some(KindServed::Served { .. }) => Ok(()),
        Some(other) => Err(other.unsupported_reason().unwrap_or_default()),
        None => Err(format!(
            "the fixture does not say whether {} is served",
            kind.kind_name()
        )),
    }
}

impl NetScenario {
    pub(super) fn gateway_kinds(&self) -> QueryResult<Vec<GatewayKindState>> {
        match &self.gateway_kinds {
            Some(k) => snapshot(k.clone()),
            None => unsupported("the fixture has no Gateway API data for this context"),
        }
    }

    pub(super) fn list_gateway(
        &self,
        kind: GatewayKind,
        scope: &ReadScope,
    ) -> QueryResult<Vec<GatewayRow>> {
        if let Err(reason) = served(kind, self.gateway_kinds.as_deref()) {
            return QueryResult::Unsupported { reason };
        }
        let mut rows: Vec<GatewayRow> = self
            .gateway
            .iter()
            .filter(|d| d.row.kind == kind)
            .filter(|d| match scope {
                ReadScope::All => true,
                ReadScope::One(ns) => !kind.namespaced() || d.row.namespace.as_ref() == Some(ns),
            })
            .map(|d| d.row.clone())
            .collect();
        rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        snapshot(rows)
    }

    pub(super) fn get_gateway(
        &self,
        context: &ContextId,
        kind: GatewayKind,
        namespace: Option<&str>,
        name: &str,
    ) -> QueryResult<GatewayDetail> {
        if let Err(reason) = served(kind, self.gateway_kinds.as_deref()) {
            return QueryResult::Unsupported { reason };
        }
        match self.gateway.iter().find(|d| {
            d.row.kind == kind && d.row.name == name && d.row.namespace.as_deref() == namespace
        }) {
            Some(d) => snapshot(d.clone()),
            None => not_found(context, namespace, kind.kind_name(), name),
        }
    }

    pub(super) fn service_routes(
        &self,
        namespace: &str,
        name: &str,
    ) -> QueryResult<Vec<ServiceRoute>> {
        let any_route = GatewayKind::ROUTES
            .iter()
            .any(|k| served(*k, self.gateway_kinds.as_deref()).is_ok());
        if !any_route {
            return unsupported(
                "no Gateway API route kind (gateway.networking.k8s.io) is served by this cluster",
            );
        }
        let of = |pred: fn(GatewayKind) -> bool| -> Vec<GatewayDetail> {
            self.gateway
                .iter()
                .filter(|d| pred(d.row.kind))
                .cloned()
                .collect()
        };
        snapshot(service_routes(
            namespace,
            name,
            &of(GatewayKind::is_route),
            &of(|k| k == GatewayKind::ReferenceGrant),
        ))
    }

    pub(super) fn admission_kinds(&self) -> QueryResult<Vec<AdmissionKindState>> {
        match &self.admission_kinds {
            Some(k) => snapshot(k.clone()),
            None => unsupported("the fixture has no admission data for this context"),
        }
    }

    fn admission_served(&self, kind: AdmissionKind) -> Result<(), String> {
        let found = self
            .admission_kinds
            .as_ref()
            .and_then(|all| all.iter().find(|s| s.kind == kind));
        match found.map(|s| &s.served) {
            Some(KindServed::Served { .. }) => Ok(()),
            Some(other) => Err(other.unsupported_reason().unwrap_or_default()),
            None => Err(format!(
                "the fixture does not say whether {} is served",
                kind.kind_name()
            )),
        }
    }

    pub(super) fn list_admission(&self, kind: AdmissionKind) -> QueryResult<Vec<AdmissionRow>> {
        if let Err(reason) = self.admission_served(kind) {
            return QueryResult::Unsupported { reason };
        }
        let mut rows: Vec<AdmissionRow> = self
            .admission
            .iter()
            .filter(|d| d.row.kind == kind)
            .map(|d| d.row.clone())
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        snapshot(rows)
    }

    pub(super) fn get_admission(
        &self,
        context: &ContextId,
        kind: AdmissionKind,
        name: &str,
    ) -> QueryResult<AdmissionDetail> {
        if let Err(reason) = self.admission_served(kind) {
            return QueryResult::Unsupported { reason };
        }
        match self
            .admission
            .iter()
            .find(|d| d.row.kind == kind && d.row.name == name)
        {
            Some(d) => snapshot(d.clone()),
            None => not_found(context, None, kind.kind_name(), name),
        }
    }
}

/// Wraps a ready answer as a backend future.
pub(super) fn ready<T: Send + 'static>(result: QueryResult<T>) -> BoxFuture<QueryResult<T>> {
    Box::pin(async move { result })
}
