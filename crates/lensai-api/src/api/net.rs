//! Gateway API and admission reads on `Api` (Wave 13, task 13a). Each is a snapshot ticket taken
//! when the read finished (rule A2); neither kind family has a watch in this task.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use lensai_core::{
    AdmissionDetail, AdmissionKind, AdmissionKindState, AdmissionRow, ContextId, GatewayDetail,
    GatewayKind, GatewayKindState, GatewayRow, NamespaceScope, QueryResult, ServiceRoute,
};
use std::sync::Arc;

impl Api {
    /// Which Gateway API kinds the cluster serves. A kind that is not installed says so with
    /// the group and kind looked for.
    pub fn gateway_kinds(&self, context: &ContextId) -> Ticket<QueryResult<Vec<GatewayKindState>>> {
        let span = tracing::info_span!("gateway_kinds", context = %context);
        let read = self.backend.gateway_kinds(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Lists one Gateway API kind in `scope`.
    pub fn gateway_list(
        &self,
        context: &ContextId,
        kind: GatewayKind,
        scope: NamespaceScope,
    ) -> Ticket<QueryResult<Vec<GatewayRow>>> {
        let span = tracing::info_span!("gateway_list", context = %context, kind = kind.kind_name());
        let read = self.backend.list_gateway(context, kind, scope);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads one Gateway API object with its listeners, parents, backends and conditions.
    pub fn gateway_detail(
        &self,
        context: &ContextId,
        kind: GatewayKind,
        namespace: Option<&str>,
        name: &str,
    ) -> Ticket<QueryResult<GatewayDetail>> {
        let span =
            tracing::info_span!("gateway_detail", context = %context, kind = kind.kind_name());
        let read = self.backend.get_gateway(context, kind, namespace, name);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// The routes that send traffic to the Service `namespace/name`, from `backendRefs`.
    pub fn service_routes(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<Vec<ServiceRoute>>> {
        let span = tracing::info_span!("service_routes", context = %context);
        let read = self.backend.service_routes(context, namespace, name);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Which admission kinds the cluster serves, including `MutatingAdmissionPolicy`.
    pub fn admission_kinds(
        &self,
        context: &ContextId,
    ) -> Ticket<QueryResult<Vec<AdmissionKindState>>> {
        let span = tracing::info_span!("admission_kinds", context = %context);
        let read = self.backend.admission_kinds(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Lists one admission kind.
    pub fn admission_list(
        &self,
        context: &ContextId,
        kind: AdmissionKind,
    ) -> Ticket<QueryResult<Vec<AdmissionRow>>> {
        let span =
            tracing::info_span!("admission_list", context = %context, kind = kind.kind_name());
        let read = self.backend.list_admission(context, kind);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads one admission object with its rules, selectors, targets and CEL text.
    pub fn admission_detail(
        &self,
        context: &ContextId,
        kind: AdmissionKind,
        name: &str,
    ) -> Ticket<QueryResult<AdmissionDetail>> {
        let span =
            tracing::info_span!("admission_detail", context = %context, kind = kind.kind_name());
        let read = self.backend.get_admission(context, kind, name);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }
}
