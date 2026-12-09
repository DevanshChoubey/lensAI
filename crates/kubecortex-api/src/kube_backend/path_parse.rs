//! Typed API objects to the path engine's facts (Wave 38). Provenance for which fields mean what:
//! the Kubernetes API reference for Service, `EndpointSlice`, Ingress and `NetworkPolicy`, read
//! 2026-12-10 (`docs/plans/wave-38.md`, K1 and K2).

use crate::path::{
    EndpointFacts, Expr, IngressBackend, IngressFacts, Labels, Op, Peer, PodFacts, PolicyFacts,
    PolicyPort, PolicyRule, PortRef, Selector, ServiceFacts, ServiceKind, ServicePort, SliceFacts,
};
use kubecortex_kube::k8s_openapi::api::core::v1::{Pod, Service};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{
    Ingress, IngressBackend as ApiBackend, NetworkPolicy, NetworkPolicyPeer, NetworkPolicyPort,
};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;

fn port_ref(p: &IntOrString) -> PortRef {
    match p {
        IntOrString::Int(n) => PortRef::Number(*n),
        IntOrString::String(s) => PortRef::Name(s.clone()),
    }
}

/// A Service.
pub(super) fn service(s: &Service) -> ServiceFacts {
    let spec = s.spec.clone().unwrap_or_default();
    let kind = match (spec.type_.as_deref(), spec.external_name) {
        (Some("ExternalName"), Some(name)) => ServiceKind::ExternalName(name),
        (Some("ExternalName"), None) => ServiceKind::ExternalName(String::new()),
        (Some(_) | None, _) => ServiceKind::Pods,
    };
    ServiceFacts {
        name: s.metadata.name.clone().unwrap_or_default(),
        namespace: s.metadata.namespace.clone().unwrap_or_default(),
        kind,
        selector: spec.selector.unwrap_or_default(),
        ports: spec
            .ports
            .unwrap_or_default()
            .into_iter()
            .map(|p| ServicePort {
                name: p.name.filter(|n| !n.is_empty()),
                port: p.port,
                target: p
                    .target_port
                    .as_ref()
                    .map_or(PortRef::Number(p.port), port_ref),
                protocol: p.protocol.unwrap_or_else(|| "TCP".to_owned()),
            })
            .collect(),
    }
}

/// An `EndpointSlice`. A missing `ready` is true (the API reference says consumers must treat an
/// unset value as ready).
pub(super) fn slice(s: &EndpointSlice) -> SliceFacts {
    SliceFacts {
        ports: s
            .ports
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.name.filter(|n| !n.is_empty()), p.port))
            .collect(),
        endpoints: s
            .endpoints
            .iter()
            .map(|e| EndpointFacts {
                ready: e.conditions.as_ref().and_then(|c| c.ready).unwrap_or(true),
                pod: e
                    .target_ref
                    .as_ref()
                    .filter(|t| t.kind.as_deref() == Some("Pod"))
                    .and_then(|t| t.name.clone()),
            })
            .collect(),
    }
}

/// A pod, as far as the policy needs.
pub(super) fn pod(p: &Pod) -> PodFacts {
    PodFacts {
        name: p.metadata.name.clone().unwrap_or_default(),
        labels: p.metadata.labels.clone().unwrap_or_default(),
        named_ports: p
            .spec
            .iter()
            .flat_map(|s| s.containers.iter())
            .flat_map(|c| c.ports.iter().flatten())
            .filter_map(|port| Some((port.name.clone()?, port.container_port)))
            .collect(),
    }
}

/// A label selector; an operator the API does not define is an error naming it.
pub(super) fn selector(s: &LabelSelector) -> Result<Selector, String> {
    let mut expressions = Vec::new();
    for e in s.match_expressions.iter().flatten() {
        let op = match e.operator.as_str() {
            "In" => Op::In,
            "NotIn" => Op::NotIn,
            "Exists" => Op::Exists,
            "DoesNotExist" => Op::DoesNotExist,
            other => {
                return Err(format!(
                    "the selector operator {other} is not one the API defines"
                ));
            }
        };
        expressions.push(Expr {
            key: e.key.clone(),
            op,
            values: e.values.clone().unwrap_or_default(),
        });
    }
    Ok(Selector {
        match_labels: s.match_labels.clone().unwrap_or_default(),
        expressions,
    })
}

fn peer(p: &NetworkPolicyPeer) -> Result<Option<Peer>, String> {
    let pods = p.pod_selector.as_ref().map(selector).transpose()?;
    let namespaces = p.namespace_selector.as_ref().map(selector).transpose()?;
    Ok(match (&p.ip_block, namespaces, pods) {
        (Some(block), _, _) => Some(Peer::IpBlock(block.cidr.clone())),
        (None, Some(n), pods) => Some(Peer::Namespaces(n, pods)),
        (None, None, Some(pods)) => Some(Peer::Pods(pods)),
        (None, None, None) => None,
    })
}

fn policy_port(p: &NetworkPolicyPort) -> PolicyPort {
    PolicyPort {
        port: p.port.as_ref().map(port_ref),
        end_port: p.end_port,
        protocol: p.protocol.clone().unwrap_or_else(|| "TCP".to_owned()),
    }
}

/// A `NetworkPolicy`. `Ingress` is among its types when `policyTypes` is empty (the API defaults it
/// in) or lists it. An empty or missing `from` or `ports` matches everything.
pub(super) fn policy(p: &NetworkPolicy) -> Result<PolicyFacts, String> {
    let name = p.metadata.name.clone().unwrap_or_default();
    let spec = p.spec.clone().unwrap_or_default();
    let ingress = spec
        .policy_types
        .as_ref()
        .is_none_or(|t| t.is_empty() || t.iter().any(|x| x == "Ingress"));
    let mut rules = Vec::new();
    for r in spec.ingress.iter().flatten() {
        let mut from = Vec::new();
        for peer_spec in r.from.iter().flatten() {
            from.extend(peer(peer_spec).map_err(|e| format!("{name}: {e}"))?);
        }
        rules.push(PolicyRule {
            ports: r.ports.iter().flatten().map(policy_port).collect(),
            from,
        });
    }
    Ok(PolicyFacts {
        selector: spec
            .pod_selector
            .as_ref()
            .map(selector)
            .transpose()
            .map_err(|e| format!("{name}: {e}"))?
            .unwrap_or_default(),
        name,
        ingress,
        rules,
    })
}

fn backend(b: &ApiBackend) -> Option<IngressBackend> {
    if let Some(s) = &b.service {
        let port = s.port.as_ref()?;
        let port = match (&port.name, port.number) {
            (Some(name), _) if !name.is_empty() => PortRef::Name(name.clone()),
            (_, Some(n)) => PortRef::Number(n),
            (_, None) => return None,
        };
        return Some(IngressBackend::Service {
            name: s.name.clone(),
            port,
        });
    }
    b.resource
        .as_ref()
        .map(|r| IngressBackend::Resource(r.kind.clone()))
}

/// Every `(host, path, backend)` of an Ingress, rules first, then the default backend.
pub(super) fn ingress_routes(i: &Ingress) -> Vec<(String, String, Option<IngressBackend>)> {
    let spec = i.spec.clone().unwrap_or_default();
    let mut out = Vec::new();
    for rule in spec.rules.iter().flatten() {
        let host = rule.host.clone().unwrap_or_default();
        for path in rule.http.iter().flat_map(|h| h.paths.iter()) {
            out.push((
                host.clone(),
                path.path.clone().unwrap_or_else(|| "/".to_owned()),
                backend(&path.backend),
            ));
        }
    }
    if let Some(default) = &spec.default_backend {
        out.push((String::new(), "(default)".to_owned(), backend(default)));
    }
    out
}

/// The Ingress as the path follows it: the first route, or the first that names `service`.
pub(super) fn ingress(i: &Ingress, service: Option<&str>) -> IngressFacts {
    let routes = ingress_routes(i);
    let chosen = match service {
        Some(name) => routes.iter().find(
            |(_, _, b)| matches!(b, Some(IngressBackend::Service { name: n, .. }) if n == name),
        ),
        None => routes.first(),
    };
    let address = i
        .status
        .iter()
        .filter_map(|s| s.load_balancer.as_ref())
        .flat_map(|l| l.ingress.iter().flatten())
        .filter_map(|a| a.ip.clone().or_else(|| a.hostname.clone()))
        .collect();
    let (host, path, backend) = chosen.cloned().unwrap_or_default();
    IngressFacts {
        host,
        path,
        backend,
        rules: routes.len(),
        address,
    }
}

/// Whether the Ingress sends anything to Service `name`.
pub(super) fn ingress_names(i: &Ingress, name: &str) -> bool {
    ingress_routes(i)
        .iter()
        .any(|(_, _, b)| matches!(b, Some(IngressBackend::Service { name: n, .. }) if n == name))
}

/// A Namespace's labels.
pub(super) fn labels_of(l: Option<Labels>) -> Labels {
    l.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Provenance: `derived` K1 and K2 (docs/plans/wave-38.md): field names and defaults from the
    // Kubernetes API reference for Service, EndpointSlice, Ingress and NetworkPolicy, read
    // 2026-12-10. The JSON is written by hand from those pages with fictional names.

    fn typed<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> T {
        serde_json::from_value(v).expect("the test object is valid")
    }

    #[test]
    fn a_service_target_port_defaults_to_its_port_and_a_name_stays_a_name() {
        let s: Service = typed(json!({
            "metadata": {"name": "gw", "namespace": "payments"},
            "spec": {"selector": {"app": "gw"}, "ports": [
                {"port": 80, "targetPort": "http"},
                {"name": "metrics", "port": 9090, "protocol": "UDP"}
            ]}
        }));
        let f = service(&s);
        assert_eq!(f.ports[0].target, PortRef::Name("http".to_owned()));
        assert_eq!(f.ports[0].protocol, "TCP");
        assert_eq!(f.ports[1].target, PortRef::Number(9090));
        assert_eq!(f.ports[1].protocol, "UDP");
        assert_eq!(f.ports[1].name.as_deref(), Some("metrics"));
        assert_eq!(f.kind, ServiceKind::Pods);
    }

    #[test]
    fn an_external_name_service_is_not_a_pod_service() {
        let s: Service = typed(json!({
            "metadata": {"name": "db"},
            "spec": {"type": "ExternalName", "externalName": "db.example.com"}
        }));
        assert_eq!(
            service(&s).kind,
            ServiceKind::ExternalName("db.example.com".to_owned())
        );
    }

    #[test]
    fn an_endpoint_with_no_ready_condition_is_ready() {
        // The API reference for EndpointConditions.ready: "A nil value should be interpreted as
        // 'true'."
        let e: EndpointSlice = typed(json!({
            "metadata": {"name": "gw-abc"},
            "addressType": "IPv4",
            "ports": [{"name": "", "port": 8080, "protocol": "TCP"}],
            "endpoints": [
                {"addresses": ["10.0.0.1"], "targetRef": {"kind": "Pod", "name": "gw-0"}},
                {"addresses": ["10.0.0.2"], "conditions": {"ready": false},
                 "targetRef": {"kind": "Pod", "name": "gw-1"}},
                {"addresses": ["10.0.0.3"], "conditions": {"ready": true}}
            ]
        }));
        let f = slice(&e);
        assert_eq!(f.ports, [(None, Some(8080))]);
        let ready: Vec<bool> = f.endpoints.iter().map(|x| x.ready).collect();
        assert_eq!(ready, [true, false, true]);
        assert_eq!(f.endpoints[2].pod, None);
    }

    #[test]
    fn a_policy_without_policy_types_isolates_ingress_and_empty_from_or_ports_match_all() {
        // NetworkPolicySpec.policyTypes: "If this field is not specified, it will default based on
        // the existence of Ingress or Egress rules; policies that contain an Egress section are
        // assumed to affect Egress, and all policies (whether or not they contain an Ingress
        // section) are assumed to affect Ingress."
        let p: NetworkPolicy = typed(json!({
            "metadata": {"name": "open", "namespace": "payments"},
            "spec": {"podSelector": {}, "ingress": [{}]}
        }));
        let f = policy(&p).expect("a policy");
        assert!(f.ingress);
        assert!(f.selector.is_empty());
        assert_eq!(f.rules.len(), 1);
        assert!(f.rules[0].from.is_empty() && f.rules[0].ports.is_empty());
        let egress_only: NetworkPolicy = typed(json!({
            "metadata": {"name": "e"},
            "spec": {"podSelector": {}, "policyTypes": ["Egress"]}
        }));
        assert!(!policy(&egress_only).expect("a policy").ingress);
    }

    #[test]
    fn peers_and_ports_are_read_as_the_api_defines_them() {
        let p: NetworkPolicy = typed(json!({
            "metadata": {"name": "p"},
            "spec": {"podSelector": {"matchLabels": {"app": "gw"}}, "ingress": [{
                "from": [
                    {"namespaceSelector": {"matchLabels": {"team": "a"}}, "podSelector": {"matchLabels": {"app": "c"}}},
                    {"podSelector": {"matchExpressions": [{"key": "tier", "operator": "In", "values": ["x"]}]}},
                    {"ipBlock": {"cidr": "10.0.0.0/8"}}
                ],
                "ports": [{"port": "http"}, {"port": 8000, "endPort": 8100, "protocol": "UDP"}]
            }]}
        }));
        let f = policy(&p).expect("a policy");
        let rule = &f.rules[0];
        assert!(
            matches!(&rule.from[0], Peer::Namespaces(n, Some(_)) if n.match_labels.get("team").map(String::as_str) == Some("a"))
        );
        assert!(matches!(&rule.from[1], Peer::Pods(s) if s.expressions.len() == 1));
        assert_eq!(rule.from[2], Peer::IpBlock("10.0.0.0/8".to_owned()));
        assert_eq!(rule.ports[0].port, Some(PortRef::Name("http".to_owned())));
        assert_eq!(rule.ports[0].protocol, "TCP");
        assert_eq!(rule.ports[1].end_port, Some(8100));
        assert_eq!(rule.ports[1].protocol, "UDP");
    }

    #[test]
    fn a_selector_operator_the_api_does_not_define_is_an_error_naming_it() {
        let p: NetworkPolicy = typed(json!({
            "metadata": {"name": "odd"},
            "spec": {"podSelector": {"matchExpressions": [{"key": "a", "operator": "Within"}]}}
        }));
        let e = policy(&p).expect_err("an error");
        assert!(e.contains("odd") && e.contains("Within"), "{e}");
    }

    #[test]
    fn an_ingress_gives_its_first_rule_its_address_and_the_count_of_routes() {
        let i: Ingress = typed(json!({
            "metadata": {"name": "web", "namespace": "payments"},
            "spec": {
                "rules": [{"host": "pay.example.com", "http": {"paths": [
                    {"path": "/", "pathType": "Prefix",
                     "backend": {"service": {"name": "gw", "port": {"number": 80}}}},
                    {"path": "/admin", "pathType": "Prefix",
                     "backend": {"service": {"name": "admin", "port": {"name": "http"}}}}
                ]}}],
                "defaultBackend": {"service": {"name": "fallback", "port": {"number": 8080}}}
            },
            "status": {"loadBalancer": {"ingress": [{"ip": "10.4.0.50"}, {"hostname": "lb.example.com"}]}}
        }));
        let f = ingress(&i, None);
        assert_eq!(f.host, "pay.example.com");
        assert_eq!(f.rules, 3);
        assert_eq!(f.address, ["10.4.0.50", "lb.example.com"]);
        assert_eq!(
            f.backend,
            Some(IngressBackend::Service {
                name: "gw".to_owned(),
                port: PortRef::Number(80)
            })
        );
        // Asked for the path that reaches Service `admin`, it follows that one.
        let admin = ingress(&i, Some("admin"));
        assert_eq!(admin.path, "/admin");
        assert_eq!(
            admin.backend,
            Some(IngressBackend::Service {
                name: "admin".to_owned(),
                port: PortRef::Name("http".to_owned())
            })
        );
        assert!(ingress_names(&i, "fallback"));
        assert!(!ingress_names(&i, "other"));
    }
}
