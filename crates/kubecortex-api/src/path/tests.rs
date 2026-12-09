//! The hop engine. Provenance: every expectation is `derived` (K1, K4 in `docs/plans/wave-38.md`,
//! with the arithmetic or reading written in the test). The facts are inputs; no test copies a report
//! the engine built.

use super::*;
use kubecortex_core::{ContextId, HopState, ObjectRef, PathVerdict, ResourceKind};
use std::time::UNIX_EPOCH;

pub(super) fn subject(kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("ctx".to_owned()),
        namespace: Some("payments".to_owned()),
        kind,
        name: name.to_owned(),
    }
}

pub(super) fn labels(pairs: &[(&str, &str)]) -> Labels {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

pub(super) fn service() -> ServiceFacts {
    ServiceFacts {
        name: "gateway".to_owned(),
        namespace: "payments".to_owned(),
        kind: ServiceKind::Pods,
        selector: labels(&[("app", "gateway")]),
        ports: vec![ServicePort {
            name: None,
            port: 80,
            target: PortRef::Name("http".to_owned()),
            protocol: "TCP".to_owned(),
        }],
    }
}

pub(super) fn slice(ready: &[bool]) -> SliceFacts {
    SliceFacts {
        ports: vec![(None, Some(8080))],
        endpoints: ready
            .iter()
            .enumerate()
            .map(|(i, r)| EndpointFacts {
                ready: *r,
                pod: Some(format!("gateway-{i}")),
            })
            .collect(),
    }
}

pub(super) fn pods(n: usize) -> Vec<PodFacts> {
    (0..n)
        .map(|i| PodFacts {
            name: format!("gateway-{i}"),
            labels: labels(&[("app", "gateway")]),
            named_ports: vec![("http".to_owned(), 8080)],
        })
        .collect()
}

pub(super) fn inputs(ready: &[bool]) -> PathInputs {
    PathInputs {
        subject: subject(ResourceKind::Service, "gateway"),
        start: Start::Service,
        service_name: "gateway".to_owned(),
        service: Read::Value(Some(service())),
        slices: Read::Value(vec![slice(ready)]),
        pods: Read::Value(pods(ready.len())),
        policies: Read::Value(Vec::new()),
        other_policy_kinds: Read::Value(Vec::new()),
        sender: Sender::None,
        source: None,
        sources: Vec::new(),
        read_at: UNIX_EPOCH,
    }
}

fn ingress(address: &[&str]) -> Start {
    Start::Ingress(IngressFacts {
        host: "pay.example.com".to_owned(),
        path: "/".to_owned(),
        backend: Some(IngressBackend::Service {
            name: "gateway".to_owned(),
            port: PortRef::Number(80),
        }),
        rules: 1,
        address: address.iter().map(|a| (*a).to_owned()).collect(),
    })
}

fn states(input: &PathInputs) -> Vec<HopState> {
    work_out(input).hops.iter().map(|h| h.state).collect()
}

#[test]
fn an_ingress_with_everything_in_place_reaches_ready_pods() {
    // derived K1: Ingress rule to Service port 80 (exists), address written, 3 of 3 endpoints
    // ready, no policy: five hops, all pass.
    let mut i = inputs(&[true, true, true]);
    i.start = ingress(&["10.4.0.50"]);
    let r = work_out(&i);
    let titles: Vec<&str> = r.hops.iter().map(|h| h.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Rule", "Address", "Service", "Ready pods", "Network policy"]
    );
    assert!(r.hops.iter().all(|h| h.state == HopState::Passes));
    assert_eq!(r.verdict(), PathVerdict::Reaches);
    assert_eq!(
        r.hops.get(3).map(|h| h.text.as_str()),
        Some("3 of 3 endpoints ready")
    );
}

#[test]
fn the_first_broken_hop_is_named_and_later_ones_are_not_checked() {
    // derived M: an Ingress with no address and a Service that does not exist. Hop 2 (Address) is
    // the first broken one, so hop 3 is Not checked even though the Service is missing too.
    let mut i = inputs(&[]);
    i.start = ingress(&[]);
    i.service = Read::Value(None);
    let r = work_out(&i);
    assert_eq!(
        r.hops.iter().map(|h| h.state).collect::<Vec<_>>(),
        [
            HopState::Passes,
            HopState::Broken,
            HopState::NotChecked,
            HopState::NotChecked,
            HopState::NotChecked
        ]
    );
    assert_eq!(r.verdict(), PathVerdict::BrokenAt(1));
    assert!(r.hops.iter().skip(2).all(|h| h.text.is_empty()));
}

#[test]
fn a_missing_service_is_broken_and_says_where() {
    let mut i = inputs(&[]);
    i.service = Read::Value(None);
    let r = work_out(&i);
    assert_eq!(r.hops.first().map(|h| h.state), Some(HopState::Broken));
    assert_eq!(
        r.hops.first().map(|h| h.text.as_str()),
        Some("Service gateway does not exist in payments")
    );
}

#[test]
fn one_of_three_ready_is_degraded_and_names_the_ready_pod() {
    // derived K1: endpoints [false, true, false]: ready 1 of 3; the others get no traffic.
    let i = inputs(&[false, true, false]);
    let r = work_out(&i);
    assert_eq!(
        r.hops.get(1).map(|h| (h.state, h.text.as_str())),
        Some((
            HopState::Degraded,
            "1 of 3 endpoints ready: gateway-1. The other 2 get no traffic"
        ))
    );
    // No policy selects anything and no sender is needed: degraded is the verdict.
    assert_eq!(r.verdict(), PathVerdict::DegradedAt(1));
}

#[test]
fn no_ready_endpoints_is_broken_and_the_policy_hop_is_not_checked() {
    let r = work_out(&inputs(&[false, false, false]));
    assert_eq!(
        states(&inputs(&[false, false, false])),
        [HopState::Passes, HopState::Broken, HopState::NotChecked]
    );
    assert_eq!(
        r.hops.get(1).map(|h| h.text.as_str()),
        Some("0 of 3 endpoints ready")
    );
}

#[test]
fn no_endpoints_says_why_from_the_selector_and_the_pods() {
    // derived K1: a selector with no pod carrying its labels gives no endpoints.
    let mut i = inputs(&[]);
    i.pods = Read::Value(Vec::new());
    assert_eq!(
        work_out(&i).hops.get(1).map(|h| h.text.clone()),
        Some("No endpoints: no pod in the namespace carries the labels app=gateway".to_owned())
    );
    // The same Service without a selector: endpoints are made by hand.
    i.service = Read::Value(Some(ServiceFacts {
        selector: Labels::new(),
        ..service()
    }));
    assert!(
        work_out(&i)
            .hops
            .get(1)
            .is_some_and(|h| h.text.contains("has no selector"))
    );
}

#[test]
fn a_port_the_service_does_not_have_is_broken() {
    let mut i = inputs(&[true]);
    i.start = Start::Ingress(IngressFacts {
        backend: Some(IngressBackend::Service {
            name: "gateway".to_owned(),
            port: PortRef::Number(8443),
        }),
        ..match ingress(&["10.4.0.50"]) {
            Start::Ingress(f) => f,
            Start::Route(_) | Start::Service => panic!("ingress() builds an Ingress"),
        }
    });
    let r = work_out(&i);
    assert_eq!(r.hops.get(2).map(|h| h.state), Some(HopState::Broken));
    assert_eq!(
        r.hops.get(2).map(|h| h.text.as_str()),
        Some("Service gateway has no port 8443 (it has 80)")
    );
}

#[test]
fn a_named_target_port_is_written_with_the_number_the_endpoints_resolve_it_to() {
    // derived K1: EndpointSlice ports carry the resolved number for a named targetPort.
    let r = work_out(&inputs(&[true]));
    assert_eq!(
        r.hops.first().map(|h| h.text.as_str()),
        Some(
            "gateway exists. Port 80 goes to targetPort http, which the endpoints resolve to 8080"
        )
    );
}

#[test]
fn an_external_name_service_has_no_pods_and_the_rest_is_not_checked() {
    let mut i = inputs(&[]);
    i.service = Read::Value(Some(ServiceFacts {
        kind: ServiceKind::ExternalName("db.example.com".to_owned()),
        ..service()
    }));
    assert_eq!(
        states(&i),
        [HopState::Passes, HopState::NotChecked, HopState::NotChecked]
    );
}

#[test]
fn an_unread_service_is_unknown_with_the_reason_never_missing() {
    let mut i = inputs(&[]);
    i.service = Read::Unread("forbidden".to_owned());
    let r = work_out(&i);
    assert!(r.hops.iter().all(|h| h.state == HopState::Unknown));
    assert!(r.hops.iter().all(|h| h.text.contains("forbidden")));
    assert_eq!(r.verdict(), PathVerdict::UnknownAt(0));
    assert_eq!(r.partial.len(), 1);
}

#[test]
fn unread_endpoint_slices_are_unknown_not_zero_ready() {
    let mut i = inputs(&[true]);
    i.slices = Read::Unread("forbidden".to_owned());
    assert_eq!(
        work_out(&i).hops.get(1).map(|h| h.state),
        Some(HopState::Unknown)
    );
}

#[test]
fn a_gateway_route_gives_a_gateway_and_a_route_hop() {
    // derived K4: Programmed on the Gateway; Accepted and ResolvedRefs on the route.
    let route = |accepted: Option<bool>| RouteFacts {
        gateway: "Gateway edge in ingress".to_owned(),
        programmed: Some(true),
        route: "HTTPRoute pay in payments".to_owned(),
        accepted,
        resolved: Some(true),
        rule: "Rule /pay goes to gateway port 80".to_owned(),
        port: Some(PortRef::Number(80)),
    };
    let mut i = inputs(&[true]);
    i.start = Start::Route(route(Some(true)));
    let r = work_out(&i);
    assert_eq!(r.hops.first().map(|h| h.title.as_str()), Some("Gateway"));
    assert_eq!(r.verdict(), PathVerdict::Reaches);
    i.start = Start::Route(route(Some(false)));
    let r = work_out(&i);
    assert_eq!(r.verdict(), PathVerdict::BrokenAt(1));
    assert_eq!(
        r.hops.get(1).map(|h| h.text.as_str()),
        Some("HTTPRoute pay in payments: Accepted is False")
    );
    // A condition the route does not carry is not read as False.
    i.start = Start::Route(route(None));
    assert_eq!(work_out(&i).verdict(), PathVerdict::UnknownAt(1));
}

#[test]
fn an_ingress_with_several_rules_follows_the_first_and_says_so() {
    let mut i = inputs(&[true]);
    let Start::Ingress(f) = ingress(&["10.4.0.50"]) else {
        return;
    };
    i.start = Start::Ingress(IngressFacts { rules: 3, ..f });
    assert_eq!(
        work_out(&i).partial,
        ["The Ingress has 3 rules; this path follows the first"]
    );
}

#[test]
fn an_ingress_resource_backend_is_unknown_not_followed() {
    let mut i = inputs(&[true]);
    let Start::Ingress(f) = ingress(&["10.4.0.50"]) else {
        return;
    };
    i.start = Start::Ingress(IngressFacts {
        backend: Some(IngressBackend::Resource("StorageBucket".to_owned())),
        ..f
    });
    assert_eq!(
        work_out(&i).hops.first().map(|h| h.state),
        Some(HopState::Unknown)
    );
}

#[test]
fn the_live_checks_may_call_the_ingress_host_and_the_service_port_the_rule_names() {
    // derived: the rule names port 80; the Service's only port is 80 and unnamed, so the proxy
    // GET goes to "80". A Service-start path has no host to call.
    let mut i = inputs(&[true]);
    i.start = ingress(&["10.4.0.50"]);
    let call = work_out(&i).call;
    assert_eq!(call.host.as_deref(), Some("pay.example.com"));
    assert_eq!(call.proxy, Some(("gateway".to_owned(), "80".to_owned())));
    let plain = work_out(&inputs(&[true])).call;
    assert_eq!(plain.host, None);
    assert_eq!(plain.proxy, Some(("gateway".to_owned(), "80".to_owned())));
    // No Service, nothing to call through the proxy.
    let mut gone = inputs(&[]);
    gone.service = Read::Value(None);
    assert_eq!(work_out(&gone).call.proxy, None);
}

#[test]
fn a_route_with_one_condition_false_is_broken_even_when_the_other_is_missing() {
    // derived K4: a condition that is False is a fact, whatever the other one says; only when no
    // condition is False and one is missing is the hop not known.
    let route = |accepted: Option<bool>, resolved: Option<bool>| RouteFacts {
        gateway: "Gateway edge in ingress".to_owned(),
        programmed: Some(true),
        route: "HTTPRoute pay in payments".to_owned(),
        accepted,
        resolved,
        rule: "Rule /pay goes to gateway port 80".to_owned(),
        port: Some(PortRef::Number(80)),
    };
    let mut i = inputs(&[true]);
    i.start = Start::Route(route(Some(false), None));
    let r = work_out(&i);
    assert_eq!(r.verdict(), PathVerdict::BrokenAt(1));
    assert_eq!(
        r.hops.get(1).map(|h| h.text.as_str()),
        Some("HTTPRoute pay in payments: Accepted is False")
    );
    i.start = Start::Route(route(None, Some(false)));
    assert_eq!(work_out(&i).verdict(), PathVerdict::BrokenAt(1));
    // One True and one missing stays not known.
    i.start = Start::Route(route(Some(true), None));
    assert_eq!(work_out(&i).verdict(), PathVerdict::UnknownAt(1));
}
