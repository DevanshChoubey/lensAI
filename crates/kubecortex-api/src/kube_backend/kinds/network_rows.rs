//! Rows for the network lists: Services, Ingresses and Network policies.

use super::common::{
    Meta, count_cell, name_cell, namespace_cell, selector_terms, status_cell, text, text_or_none,
};
use kubecortex_core::{Cell, Tone};
use kubecortex_kube::k8s_openapi::api::core::v1::Service;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};

/// What the `EndpointSlices` say about one service: endpoints ready out of all endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct EndpointCounts {
    pub(super) ready: u32,
    pub(super) total: u32,
}

/// Whether the service is headless: `spec.clusterIP` is the literal `None`.
pub(super) fn is_headless(service: &Service) -> bool {
    service
        .spec
        .as_ref()
        .and_then(|s| s.cluster_ip.as_deref())
        .is_some_and(|ip| ip == "None")
}

/// Whether the service maps to a DNS name rather than to endpoints (type `ExternalName`).
pub(super) fn is_external_name(service: &Service) -> bool {
    service
        .spec
        .as_ref()
        .and_then(|s| s.type_.as_deref())
        .is_some_and(|t| t == "ExternalName")
}

/// The ports as `80/TCP, 443/TCP`; the protocol defaults to TCP (Service v1 reference).
pub(super) fn ports_text(service: &Service) -> Option<String> {
    let ports = service.spec.as_ref()?.ports.as_ref()?;
    let items: Vec<String> = ports
        .iter()
        .map(|p| format!("{}/{}", p.port, p.protocol.as_deref().unwrap_or("TCP")))
        .collect();
    (!items.is_empty()).then(|| items.join(", "))
}

/// Services: Name, Namespace, Type, Cluster IP, Ports, Endpoints. `endpoints` is the cell the
/// caller worked out from the `EndpointSlices` (or why it could not).
pub(super) fn service_cells(
    service: &Service,
    m: &Meta,
    endpoints: Cell,
) -> Result<Vec<Cell>, String> {
    let spec = service.spec.as_ref().ok_or("it has no spec")?;
    // The mock shows a headless service's type as Headless (its `spec.type` is ClusterIP).
    let kind = if is_headless(service) {
        "Headless"
    } else {
        spec.type_.as_deref().unwrap_or("ClusterIP")
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        text(kind),
        text_or_none(spec.cluster_ip.as_deref()),
        ports_text(service).map_or(Cell::None, Cell::Text),
        endpoints,
    ])
}

/// The Endpoints cell from counts (`Ready` of `total`), `None` for an `ExternalName` service.
pub(super) fn endpoints_cell(service: &Service, counts: Option<EndpointCounts>) -> Cell {
    if is_external_name(service) {
        return Cell::None;
    }
    match counts {
        Some(c) => count_cell(c.ready, c.total),
        // A service with no `EndpointSlice` has no endpoints: counted from a complete list.
        None => count_cell(0, 0),
    }
}

/// The addresses a load balancer reported, in order (`ip` then `hostname` of each entry).
fn addresses<'a>(entries: impl Iterator<Item = (Option<&'a str>, Option<&'a str>)>) -> Vec<String> {
    entries
        .filter_map(|(ip, hostname)| {
            ip.filter(|v| !v.is_empty())
                .or(hostname.filter(|v| !v.is_empty()))
        })
        .map(str::to_owned)
        .collect()
}

/// Ingresses: Name, Namespace, Class, Hosts, Address.
pub(super) fn ingress_cells(ingress: &Ingress, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = ingress.spec.as_ref().ok_or("it has no spec")?;
    let class = spec.ingress_class_name.clone().or_else(|| {
        // The deprecated annotation still names the class on older objects.
        ingress
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get("kubernetes.io/ingress.class").cloned())
    });
    let mut hosts: Vec<String> = Vec::new();
    for rule in spec.rules.iter().flatten() {
        let host = rule.host.clone().unwrap_or_else(|| "*".to_owned());
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    let found = addresses(
        ingress
            .status
            .iter()
            .filter_map(|s| s.load_balancer.as_ref())
            .flat_map(|lb| lb.ingress.iter().flatten())
            .map(|i| (i.ip.as_deref(), i.hostname.as_deref())),
    );
    let address = if found.is_empty() {
        status_cell(Tone::Warn, "No address yet")
    } else {
        text(found.join(", "))
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        text_or_none(class.as_deref()),
        if hosts.is_empty() {
            Cell::None
        } else {
            text(hosts.join(", "))
        },
        address,
    ])
}

/// The policy types a network policy applies to. The API defaults an absent list to Ingress,
/// plus Egress when the policy has egress rules (`NetworkPolicy` v1 reference, `policyTypes`).
pub(super) fn policy_types(policy: &NetworkPolicy) -> Vec<String> {
    let Some(spec) = policy.spec.as_ref() else {
        return Vec::new();
    };
    if let Some(types) = spec.policy_types.as_ref().filter(|t| !t.is_empty()) {
        return types.clone();
    }
    let mut types = vec!["Ingress".to_owned()];
    if spec.egress.as_ref().is_some_and(|e| !e.is_empty()) {
        types.push("Egress".to_owned());
    }
    types
}

/// The pod selector of a policy as text; an empty selector selects every pod in the namespace.
pub(super) fn pod_selector_text(policy: &NetworkPolicy) -> Result<String, String> {
    let terms = match policy.spec.as_ref().and_then(|s| s.pod_selector.as_ref()) {
        Some(selector) => selector_terms(selector)?,
        None => Vec::new(),
    };
    Ok(if terms.is_empty() {
        "all pods".to_owned()
    } else {
        terms.join(", ")
    })
}

/// Network policies: Name, Namespace, Pod selector, Policy types.
pub(super) fn network_policy_cells(policy: &NetworkPolicy, m: &Meta) -> Result<Vec<Cell>, String> {
    policy.spec.as_ref().ok_or("it has no spec")?;
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        text(pod_selector_text(policy)?),
        text(policy_types(policy).join(", ")),
    ])
}
