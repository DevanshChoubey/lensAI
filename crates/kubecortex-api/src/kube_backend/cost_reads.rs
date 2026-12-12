//! The Cost read (Wave 40, IR-W40-INS-3): `OpenCost`'s allocation API through the API server's
//! service proxy, the way the Prometheus source is asked (`kubecortex_kube::prometheus`: the same
//! proxy path, body cap, timeout and failure classification). Nothing is installed or changed.
//!
//! The Service is the one labelled `app.kubernetes.io/name=opencost` (plan, area 3). A 403 from
//! the API server is [`CostSourceStatus::ProxyForbidden`], confirmed by a
//! `SelfSubjectAccessReview` for `get services/proxy`; every other failure is `Unreachable`
//! with the reason, and none is shown as no data (rule A1).

use super::access_review::{Verdict, review};
use super::classify::query_error;
use super::kube_error::call;
use super::reads::read_value;
use crate::backend::BoxFuture;
use kubecortex_core::{
    ContextId, CostGroup, CostReply, CostSourceStatus, CostWindow, OpenCostService, ProxyAccess,
    QueryError, QueryErrorKind, QueryResult, Target, parse_allocations,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::api::core::v1::Service;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{Api, Client};
use kubecortex_kube::prometheus::{
    self as prom, PrometheusError, ProxyFailure, get_proxied_bytes, proxied_path,
};
use std::sync::Arc;

/// The label that names the `OpenCost` Service.
const LABEL: &str = "app.kubernetes.io/name=opencost";
/// `OpenCost`'s API port, as the docs' examples use it.
const PORT: i32 = 9003;

fn target(context: &ContextId, name: Option<&str>) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: "Service".to_owned(),
        name: name.map(str::to_owned),
    }
}

/// The path and query `OpenCost` is asked: `/allocation/compute?window=7d&aggregate=namespace&
/// includeIdle=false`.
fn suffix(window: CostWindow, group: CostGroup) -> String {
    format!(
        "/allocation/compute?window={}&aggregate={}&includeIdle=false",
        window.param(),
        prom::encode_query(group.aggregate())
    )
}

fn unreachable(service: Option<OpenCostService>, detail: String) -> CostSourceStatus {
    CostSourceStatus::Unreachable { service, detail }
}

fn reply(
    source: CostSourceStatus,
    window: CostWindow,
    group: CostGroup,
    rows: Vec<kubecortex_core::CostRow>,
) -> QueryResult<CostReply> {
    read_value(CostReply {
        source,
        window,
        group,
        rows,
    })
}

async fn find_service(client: &Client, context: &ContextId) -> Result<Option<Service>, String> {
    let api: Api<Service> = Api::all(client.clone());
    let list = call(api.list(&ListParams::default().labels(LABEL)))
        .await
        .map_err(|e| {
            format!(
                "listing Services failed: {}",
                e.to_query_error(&target(context, None)).message
            )
        })?;
    let mut found = list.items;
    found.sort_by(|a, b| {
        (&a.metadata.namespace, &a.metadata.name).cmp(&(&b.metadata.namespace, &b.metadata.name))
    });
    Ok(found.into_iter().next())
}

fn service_of(found: &Service) -> Option<OpenCostService> {
    let has_port = found
        .spec
        .iter()
        .flat_map(|s| s.ports.iter().flatten())
        .any(|p| p.port == PORT);
    has_port.then(|| OpenCostService {
        namespace: found.metadata.namespace.clone().unwrap_or_default(),
        service: found.metadata.name.clone().unwrap_or_default(),
        port: 9003,
        version: found
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get("app.kubernetes.io/version"))
            .cloned(),
    })
}

/// Whether the account may `get services/proxy` on the Service, asked of the API server.
async fn proxy_access(client: Client, service: &OpenCostService) -> ProxyAccess {
    let attributes = ResourceAttributes {
        namespace: Some(service.namespace.clone()),
        verb: Some("get".to_owned()),
        resource: Some("services".to_owned()),
        subresource: Some("proxy".to_owned()),
        // The proxy's name part is `service:port` (pending: confirmed against a live API server).
        name: Some(format!("{}:{}", service.service, service.port)),
        ..ResourceAttributes::default()
    };
    match review(client, attributes).await {
        Ok(Ok(Verdict::Denied { .. })) => ProxyAccess::Denied,
        Ok(Ok(Verdict::Allowed)) => ProxyAccess::Allowed,
        Ok(Err(_)) | Err(_) => ProxyAccess::NotChecked,
    }
}

async fn read_all(
    client: Client,
    context: ContextId,
    window: CostWindow,
    group: CostGroup,
) -> QueryResult<CostReply> {
    let found = match find_service(&client, &context).await {
        Ok(f) => f,
        Err(detail) => return reply(unreachable(None, detail), window, group, Vec::new()),
    };
    let Some(found) = found else {
        return reply(CostSourceStatus::NotInstalled, window, group, Vec::new());
    };
    let Some(service) = service_of(&found) else {
        let detail = format!(
            "the Service {} has no port {PORT}, where OpenCost serves its API",
            found.metadata.name.as_deref().unwrap_or("")
        );
        return reply(unreachable(None, detail), window, group, Vec::new());
    };
    let path = proxied_path(
        &service.namespace,
        &service.service,
        PORT,
        &suffix(window, group),
    );
    let body = match get_proxied_bytes(&client, &path).await {
        Ok(b) => b,
        Err(PrometheusError::Proxy(ProxyFailure::Forbidden { message })) => {
            let review = proxy_access(client, &service).await;
            let source = CostSourceStatus::ProxyForbidden {
                service,
                detail: message,
                review,
            };
            return reply(source, window, group, Vec::new());
        }
        Err(PrometheusError::Proxy(ProxyFailure::ApiServerUnauthorized { message })) => {
            return QueryResult::Error(QueryError {
                kind: QueryErrorKind::AuthExpired,
                target: target(&context, Some(&service.service)),
                message,
            });
        }
        Err(error) => {
            return reply(
                unreachable(Some(service), error.to_string()),
                window,
                group,
                Vec::new(),
            );
        }
    };
    match parse_allocations(&body, group) {
        Ok(rows) if rows.is_empty() => {
            reply(CostSourceStatus::NoData { service }, window, group, rows)
        }
        Ok(rows) => reply(CostSourceStatus::Reachable { service }, window, group, rows),
        Err(error) => reply(
            unreachable(Some(service), error.to_string()),
            window,
            group,
            Vec::new(),
        ),
    }
}

/// IR-W40-INS-3.
pub(super) fn cost_allocations(
    cache: Arc<ClientCache>,
    context: &ContextId,
    window: CostWindow,
    group: CostGroup,
) -> BoxFuture<QueryResult<CostReply>> {
    let context = context.clone();
    Box::pin(async move {
        match cache.get(&context.0).await {
            Ok(client) => read_all(client, context, window, group).await,
            Err(message) => QueryResult::Error(query_error(&target(&context, None), &message)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_the_documented_allocation_path_with_idle_off() {
        // derived: opencost.io/docs/integrations/api (read 2026-12-12): window, aggregate
        // (comma lists accepted) and includeIdle (default false) are query parameters; the plan
        // names the path /allocation/compute. Commas are percent-encoded as in any query value.
        assert_eq!(
            suffix(CostWindow::Week, CostGroup::Namespace),
            "/allocation/compute?window=7d&aggregate=namespace&includeIdle=false"
        );
        assert_eq!(
            suffix(CostWindow::Month, CostGroup::Workload),
            "/allocation/compute?window=30d&aggregate=namespace%2CcontrollerKind%2Ccontroller&includeIdle=false"
        );
        assert_eq!(
            proxied_path("opencost", "opencost", 9003, "/x"),
            "/api/v1/namespaces/opencost/services/opencost:9003/proxy/x"
        );
    }

    fn service(ports: &[i32]) -> Service {
        use kubecortex_kube::k8s_openapi::api::core::v1::{ServicePort, ServiceSpec};
        Service {
            metadata: kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta {
                name: Some("opencost".to_owned()),
                namespace: Some("opencost".to_owned()),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                ports: Some(
                    ports
                        .iter()
                        .map(|p| ServicePort {
                            port: *p,
                            ..Default::default()
                        })
                        .collect(),
                ),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_service_without_port_9003_is_not_used() {
        // derived: plan area 3 reads OpenCost on port 9003; a Service that does not expose it is
        // reported as such, not asked on another port.
        assert!(service_of(&service(&[9090])).is_none());
        assert_eq!(
            service_of(&service(&[9090, 9003])).map(|s| s.port),
            Some(9003)
        );
    }
}
