//! Fictional path inputs for the demo cluster (tests and headless renders; rule E7). They follow
//! the mock's states (`gpath`, `gpsrc`) with the app's own senders: the Service `payments-gateway`
//! in `payments`, the Ingresses `shop` and `dashboards`. Nothing here is read from anywhere.

use super::{
    EndpointFacts, IngressBackend, IngressFacts, Labels, OtherPolicyKind, PathInputs, Peer,
    PodFacts, PolicyFacts, PolicyPort, PolicyRule, PortRef, Read, Selector, Sender, SenderPods,
    ServiceFacts, ServiceKind, ServicePort, SliceFacts, Start, peer_sources,
};
use crate::FixtureBackend;
use kubecortex_core::{ContextId, ObjectRef, PathSource, ResourceKind};
use std::time::UNIX_EPOCH;

/// How the `payments-gateway` Service stands (`gpath`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayState {
    /// One of three pods is ready.
    Degraded,
    /// No pod is ready.
    NoPods,
    /// A policy kind the app does not read also serves the cluster.
    UnreadKind,
}

/// Where the `payments-gateway` path starts (`gpsrc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayFrom {
    /// Pods a policy names (`app=checkout-api` in `checkout`).
    Checkout,
    /// The Ingress `shop`.
    Ingress,
}

fn labels(pairs: &[(&str, &str)]) -> Labels {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn subject(context: &str, kind: ResourceKind, ns: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId(context.to_owned()),
        namespace: Some(ns.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn pods(app: &str, n: usize, port: i32) -> Vec<PodFacts> {
    (0..n)
        .map(|i| PodFacts {
            name: format!("{app}-{i}"),
            labels: labels(&[("app", app)]),
            named_ports: vec![("http".to_owned(), port)],
        })
        .collect()
}

fn slice(app: &str, ready: &[bool], port: i32) -> SliceFacts {
    SliceFacts {
        ports: vec![(None, Some(port))],
        endpoints: ready
            .iter()
            .enumerate()
            .map(|(i, r)| EndpointFacts {
                ready: *r,
                pod: Some(format!("{app}-{i}")),
            })
            .collect(),
    }
}

fn service(name: &str, ns: &str, app: &str) -> ServiceFacts {
    ServiceFacts {
        name: name.to_owned(),
        namespace: ns.to_owned(),
        kind: ServiceKind::Pods,
        selector: labels(&[("app", app)]),
        ports: vec![ServicePort {
            name: None,
            port: 80,
            target: PortRef::Name("http".to_owned()),
            protocol: "TCP".to_owned(),
        }],
    }
}

fn policies() -> Vec<PolicyFacts> {
    vec![
        PolicyFacts {
            name: "payments-default-deny".to_owned(),
            selector: Selector::default(),
            ingress: true,
            rules: Vec::new(),
        },
        PolicyFacts {
            name: "allow-checkout-to-gateway".to_owned(),
            selector: Selector::labels(&[("app", "payments-gateway")]),
            ingress: true,
            rules: vec![PolicyRule {
                ports: vec![PolicyPort {
                    port: Some(PortRef::Number(8080)),
                    end_port: None,
                    protocol: "TCP".to_owned(),
                }],
                from: vec![Peer::Namespaces(
                    Selector::labels(&[("kubernetes.io/metadata.name", "checkout")]),
                    Some(Selector::labels(&[("app", "checkout-api")])),
                )],
            }],
        },
    ]
}

/// The Service `payments-gateway` on `context`.
#[must_use]
pub fn payments_gateway(context: &str, state: GatewayState, from: GatewayFrom) -> PathInputs {
    let ready: &[bool] = match state {
        GatewayState::NoPods => &[false, false, false],
        GatewayState::Degraded | GatewayState::UnreadKind => &[false, true, false],
    };
    let policies = policies();
    let mut sources = peer_sources(&policies, "payments");
    sources.push(PathSource {
        label: "From Ingress shop".to_owned(),
        key: "ingress|shop".to_owned(),
    });
    let (start, sender, source) = match from {
        GatewayFrom::Checkout => (
            Start::Service,
            Sender::Pods(SenderPods {
                label: "pods app=checkout-api in checkout".to_owned(),
                namespace: "checkout".to_owned(),
                namespace_labels: Some(labels(&[("kubernetes.io/metadata.name", "checkout")])),
                pods: vec![labels(&[("app", "checkout-api")])],
            }),
            sources.first().cloned(),
        ),
        GatewayFrom::Ingress => (
            Start::Ingress(IngressFacts {
                host: "pay.example.com".to_owned(),
                path: "/pay".to_owned(),
                backend: Some(IngressBackend::Service {
                    name: "payments-gateway".to_owned(),
                    port: PortRef::Number(80),
                }),
                rules: 1,
                address: vec!["10.4.0.50".to_owned()],
            }),
            Sender::Unknown("which pods are the ingress controller is not known".to_owned()),
            sources.iter().find(|s| s.key == "ingress|shop").cloned(),
        ),
    };
    let other = match state {
        GatewayState::UnreadKind => vec![OtherPolicyKind {
            kind: "CiliumNetworkPolicy".to_owned(),
            group: "cilium.io".to_owned(),
        }],
        GatewayState::Degraded | GatewayState::NoPods => Vec::new(),
    };
    PathInputs {
        subject: subject(
            context,
            ResourceKind::Service,
            "payments",
            "payments-gateway",
        ),
        start,
        service_name: "payments-gateway".to_owned(),
        service: Read::Value(Some(service(
            "payments-gateway",
            "payments",
            "payments-gateway",
        ))),
        slices: Read::Value(vec![slice("payments-gateway", ready, 8080)]),
        pods: Read::Value(pods("payments-gateway", ready.len(), 8080)),
        policies: Read::Value(policies),
        other_policy_kinds: Read::Value(other),
        sender,
        source,
        sources,
        read_at: UNIX_EPOCH,
    }
}

/// The Ingress `shop`: a rule to `edge-proxy`, an address, one ready pod (the demo has one), no policy.
#[must_use]
pub fn shop_ingress(context: &str) -> PathInputs {
    PathInputs {
        subject: subject(context, ResourceKind::Ingress, "ingress", "shop"),
        start: Start::Ingress(IngressFacts {
            host: "shop.example.com".to_owned(),
            path: "/".to_owned(),
            backend: Some(IngressBackend::Service {
                name: "edge-proxy".to_owned(),
                port: PortRef::Number(80),
            }),
            rules: 1,
            address: vec!["10.4.0.50".to_owned()],
        }),
        service_name: "edge-proxy".to_owned(),
        service: Read::Value(Some(service("edge-proxy", "ingress", "edge-proxy"))),
        slices: Read::Value(vec![slice("edge-proxy", &[true], 8080)]),
        pods: Read::Value(pods("edge-proxy", 1, 8080)),
        policies: Read::Value(Vec::new()),
        other_policy_kinds: Read::Value(Vec::new()),
        sender: Sender::Unknown("which pods are the ingress controller is not known".to_owned()),
        source: None,
        sources: Vec::new(),
        read_at: UNIX_EPOCH,
    }
}

/// The Ingress `dashboards`: no address and a Service that does not exist.
#[must_use]
pub fn dashboards_ingress(context: &str) -> PathInputs {
    PathInputs {
        subject: subject(context, ResourceKind::Ingress, "monitoring", "dashboards"),
        start: Start::Ingress(IngressFacts {
            host: "dash.example.com".to_owned(),
            path: "/".to_owned(),
            backend: Some(IngressBackend::Service {
                name: "dash-web".to_owned(),
                port: PortRef::Number(80),
            }),
            rules: 1,
            address: Vec::new(),
        }),
        service_name: "dash-web".to_owned(),
        service: Read::Value(None),
        slices: Read::Value(Vec::new()),
        pods: Read::Value(Vec::new()),
        policies: Read::Value(Vec::new()),
        other_policy_kinds: Read::Value(Vec::new()),
        sender: Sender::Unknown("which pods are the ingress controller is not known".to_owned()),
        source: None,
        sources: Vec::new(),
        read_at: UNIX_EPOCH,
    }
}

/// Scripts the demo paths into `backend`: `payments-gateway` for a state and a start (the
/// default, no source asked, is the checkout pods), and both Ingresses.
pub fn script_demo(backend: &FixtureBackend, context: &str, state: GatewayState) {
    let gateway = subject(
        context,
        ResourceKind::Service,
        "payments",
        "payments-gateway",
    );
    for from in [GatewayFrom::Checkout, GatewayFrom::Ingress] {
        let inputs = payments_gateway(context, state, from);
        let key = inputs.source.as_ref().map(|s| s.key.clone());
        backend.script_path(&gateway, key.as_deref(), inputs.clone());
        if from == GatewayFrom::Checkout {
            // Opening the tab asks for no source: the first one offered is chosen.
            let mut first = inputs;
            first.source = first.sources.first().cloned();
            backend.script_path(&gateway, None, first);
        }
    }
    backend.script_path(
        &subject(context, ResourceKind::Ingress, "ingress", "shop"),
        None,
        shop_ingress(context),
    );
    backend.script_path(
        &subject(context, ResourceKind::Ingress, "monitoring", "dashboards"),
        None,
        dashboards_ingress(context),
    );
}
