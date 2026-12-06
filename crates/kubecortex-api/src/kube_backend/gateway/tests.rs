// Provenance: `derived` from the Gateway API reference, fetched 2026-11-30 from gateway-api.sigs.k8s.io/reference/api-spec/main/spec/ (read:
// characters 0 to 300000 of 338458 only): ParentReference group/kind/namespace defaults,
// ListenerStatus, RouteParentStatus, ReferenceGrant from/to, PolicyStatus ancestors. NOT read
// from the reference: BackendObjectReference defaults (group empty, kind Service), the BackendRef
// weight default, the BackendTLSPolicy fields. Tests relying on those say `pending:` inside.
// JSON is written by hand in the documented shape; no output of this code is used as an
// expected value. Fictional names (rule E7).

use super::parse_object;
use kubecortex_core::{
    AllowedFrom, CondState, GatewayBody, GatewayFacts, GatewayKind, GwCondition, Health, Known,
    TlsMode,
};
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};

fn parse(kind: GatewayKind, v: &Value) -> kubecortex_core::GatewayDetail {
    parse_object(kind, v).expect("fixture parses")
}

fn status_of(c: &GwCondition) -> Option<CondState> {
    c.status.value().copied()
}

#[test]
fn gateway_listeners_join_status_by_name_with_attached_routes() {
    // derived: Gateway.spec.listeners[] has name, port, protocol, hostname, tls.mode (Terminate
    // or Passthrough) and allowedRoutes.namespaces.from (All, Same, Selector, None; default
    // Same). Gateway.status.listeners[] is matched by name and holds attachedRoutes,
    // supportedKinds[].kind and conditions. 2 + 0 attached routes sum to 2.
    let v = json!({
        "metadata": {"name": "edge", "namespace": "payments", "creationTimestamp": "2026-11-01T10:00:00Z"},
        "spec": {"gatewayClassName": "edge-example", "listeners": [
            {"name": "https", "port": 443, "protocol": "HTTPS", "hostname": "pay.example.com",
             "tls": {"mode": "Terminate"}, "allowedRoutes": {"namespaces": {"from": "All"}}},
            {"name": "http", "port": 80, "protocol": "HTTP"}
        ]},
        "status": {
            "addresses": [{"type": "IPAddress", "value": "10.0.4.20"}],
            "conditions": [
                {"type": "Accepted", "status": "True", "reason": "Accepted"},
                {"type": "Programmed", "status": "True", "reason": "Programmed"}],
            "listeners": [
                {"name": "http", "attachedRoutes": 0, "supportedKinds": [{"kind": "HTTPRoute"}],
                 "conditions": [{"type": "Accepted", "status": "True", "reason": "Accepted"}]},
                {"name": "https", "attachedRoutes": 2, "supportedKinds": [{"kind": "HTTPRoute"}, {"kind": "GRPCRoute"}],
                 "conditions": []}]
        }
    });
    let d = parse(GatewayKind::Gateway, &v);
    assert_eq!(d.row.health, Health::Healthy);
    assert_eq!(
        d.row.facts,
        GatewayFacts::Gateway {
            class: "edge-example".to_owned(),
            listeners: 2,
            attached_routes: Some(2),
            addresses: vec!["10.0.4.20".to_owned()],
        }
    );
    let GatewayBody::Gateway { listeners, .. } = d.body else {
        panic!("not a gateway body")
    };
    assert_eq!(listeners[0].name, "https");
    assert_eq!(listeners[0].attached_routes, Some(2));
    assert_eq!(
        listeners[0].tls_mode,
        Some(Known::Value(TlsMode::Terminate))
    );
    assert_eq!(listeners[0].allowed_from, Known::Value(AllowedFrom::All));
    assert_eq!(listeners[0].supported_kinds, vec!["HTTPRoute", "GRPCRoute"]);
    // No allowedRoutes block: the default is Same. No tls block: no mode.
    assert_eq!(listeners[1].allowed_from, Known::Value(AllowedFrom::Same));
    assert_eq!(listeners[1].tls_mode, None);
    assert_eq!(listeners[1].attached_routes, Some(0));
    assert_eq!(listeners[1].conditions.len(), 1);
}

#[test]
fn a_listener_without_status_has_no_attached_count_never_zero() {
    // derived: status.listeners is written by the controller; before it does, the count is
    // unknown, so the Gateway's total is None too (rule A1).
    let v = json!({
        "metadata": {"name": "edge", "namespace": "payments"},
        "spec": {"gatewayClassName": "c", "listeners": [{"name": "a", "port": 80, "protocol": "HTTP"}]}
    });
    let d = parse(GatewayKind::Gateway, &v);
    let GatewayBody::Gateway { listeners, .. } = &d.body else {
        panic!("not a gateway body")
    };
    assert_eq!(listeners[0].attached_routes, None);
    assert!(matches!(
        d.row.facts,
        GatewayFacts::Gateway {
            attached_routes: None,
            ..
        }
    ));
    assert_eq!(d.row.health, Health::NoStatus);
}

#[test]
fn closed_values_outside_the_reference_are_unsupported_and_reasons_stay_verbatim() {
    // derived: tls.mode is Terminate or Passthrough; allowedRoutes.namespaces.from is All, Same,
    // Selector or None; condition status is True, False or Unknown. Other strings are
    // Unsupported. Reason strings are free text and are shown as written.
    let v = json!({
        "metadata": {"name": "edge", "namespace": "p"},
        "spec": {"gatewayClassName": "c", "listeners": [
            {"name": "a", "port": 1, "protocol": "example.com/CUSTOM", "tls": {"mode": "Bridge"},
             "allowedRoutes": {"namespaces": {"from": "Everyone"}}}]},
        "status": {"conditions": [{"type": "Accepted", "status": "Perhaps", "reason": "SomeNewReason"}]}
    });
    let d = parse(GatewayKind::Gateway, &v);
    let GatewayBody::Gateway { listeners, .. } = &d.body else {
        panic!("not a gateway body")
    };
    assert_eq!(listeners[0].protocol, "example.com/CUSTOM");
    assert!(matches!(
        listeners[0].tls_mode,
        Some(Known::Unsupported { .. })
    ));
    assert!(matches!(
        listeners[0].allowed_from,
        Known::Unsupported { .. }
    ));
    assert!(matches!(d.row.health, Health::Unsupported { .. }));
    assert_eq!(d.conditions[0].reason, "SomeNewReason");
    assert_eq!(status_of(&d.conditions[0]), None);
}

#[test]
fn route_parents_and_backends_get_the_api_defaults() {
    // pending: the backendRef defaults (group empty, kind Service, weight 1) were not confirmed in the pages read; ParentReference defaults were.
    // derived: ParentReference group defaults to gateway.networking.k8s.io and kind to Gateway,
    // namespace to the route's; BackendRef group defaults to "" (core), kind to Service,
    // namespace to the route's, weight to 1. status.parents[] is matched to the spec's ref and
    // carries controllerName and conditions (Accepted, ResolvedRefs).
    let v = json!({
        "metadata": {"name": "api", "namespace": "payments"},
        "spec": {
            "hostnames": ["pay.example.com"],
            "parentRefs": [{"name": "edge", "sectionName": "https"}],
            "rules": [{"backendRefs": [
                {"name": "gateway", "port": 8080, "weight": 90},
                {"name": "canary", "namespace": "payments", "port": 8080, "weight": 10},
                {"name": "other", "group": "example.com", "kind": "Bucket"}]}]
        },
        "status": {"parents": [{
            "parentRef": {"name": "edge", "sectionName": "https"},
            "controllerName": "example.com/gateway-controller",
            "conditions": [
                {"type": "Accepted", "status": "True", "reason": "Accepted"},
                {"type": "ResolvedRefs", "status": "False", "reason": "RefNotPermitted", "message": "no grant"}]
        }]}
    });
    let d = parse(GatewayKind::HttpRoute, &v);
    let GatewayBody::Route {
        hostnames,
        parents,
        rules,
    } = &d.body
    else {
        panic!("not a route body")
    };
    assert_eq!(hostnames, &vec!["pay.example.com".to_owned()]);
    assert_eq!(parents.len(), 1);
    assert_eq!(parents[0].parent.group, "gateway.networking.k8s.io");
    assert_eq!(parents[0].parent.kind, "Gateway");
    assert_eq!(parents[0].parent.namespace.as_deref(), Some("payments"));
    assert_eq!(parents[0].parent.section.as_deref(), Some("https"));
    assert_eq!(parents[0].controller, "example.com/gateway-controller");
    assert_eq!(parents[0].conditions.len(), 2);
    let b = &rules[0].backends;
    assert_eq!(
        (b[0].target.kind.as_str(), b[0].target.group.as_str()),
        ("Service", "")
    );
    assert_eq!(b[0].target.namespace.as_deref(), Some("payments"));
    assert_eq!((b[0].weight, b[1].weight, b[2].weight), (90, 10, 1));
    assert_eq!(
        (b[2].target.group.as_str(), b[2].target.kind.as_str()),
        ("example.com", "Bucket")
    );
    assert_eq!(
        d.row.health,
        Health::Failing {
            condition: "ResolvedRefs".to_owned(),
            reason: "RefNotPermitted".to_owned()
        }
    );
    assert!(matches!(
        d.row.facts,
        GatewayFacts::Route {
            parents: 1,
            backends: 3,
            ..
        }
    ));
}

#[test]
fn a_parent_status_the_spec_no_longer_lists_is_kept() {
    // derived: status.parents may name a parent that was removed from spec.parentRefs until the
    // controller catches up; hiding it would show stale state as absent.
    let v = json!({
        "metadata": {"name": "r", "namespace": "n"},
        "spec": {"parentRefs": [{"name": "a"}], "rules": []},
        "status": {"parents": [{"parentRef": {"name": "gone"}, "controllerName": "c", "conditions": []}]}
    });
    let d = parse(GatewayKind::TcpRoute, &v);
    let GatewayBody::Route { parents, .. } = &d.body else {
        panic!("not a route body")
    };
    let names: Vec<_> = parents
        .iter()
        .filter_map(|p| p.parent.name.clone())
        .collect();
    assert_eq!(names, vec!["a", "gone"]);
    assert!(matches!(
        d.row.facts,
        GatewayFacts::Route { parents: 1, .. }
    ));
}

#[test]
fn reference_grant_and_backend_tls_policy_fields() {
    // pending: the ReferenceGrant half is derived from the page; the BackendTLSPolicy fields (targetRefs, hostname, wellKnownCACertificates, caCertificateRefs) were not read from the reference.
    // derived: ReferenceGrant.spec.from[] {group, kind, namespace} and to[] {group, kind, name?}
    // (no status). BackendTLSPolicy.spec.targetRefs[] {group, kind, name, sectionName},
    // validation {hostname, wellKnownCACertificates, caCertificateRefs}, status.ancestors[]
    // {ancestorRef, controllerName, conditions}.
    let g = json!({
        "metadata": {"name": "allow", "namespace": "payments"},
        "spec": {
            "from": [{"group": "gateway.networking.k8s.io", "kind": "HTTPRoute", "namespace": "checkout"}],
            "to": [{"group": "", "kind": "Service"}, {"group": "", "kind": "Service", "name": "gateway"}]
        }
    });
    let d = parse(GatewayKind::ReferenceGrant, &g);
    assert_eq!(d.row.health, Health::NoStatus);
    let GatewayBody::Grant { from, to } = &d.body else {
        panic!("not a grant body")
    };
    assert_eq!(from[0].namespace, "checkout");
    assert_eq!(
        (to[0].name.clone(), to[1].name.clone()),
        (None, Some("gateway".to_owned()))
    );

    let p = json!({
        "metadata": {"name": "tls", "namespace": "payments"},
        "spec": {"targetRefs": [{"group": "", "kind": "Service", "name": "gateway"}],
                 "validation": {"hostname": "gateway.example.com", "wellKnownCACertificates": "System"}},
        "status": {"ancestors": [{"ancestorRef": {"name": "edge"}, "controllerName": "c",
            "conditions": [{"type": "Accepted", "status": "True", "reason": "Accepted"}]}]}
    });
    let d = parse(GatewayKind::BackendTlsPolicy, &p);
    assert_eq!(d.row.health, Health::Healthy);
    let GatewayBody::BackendTls {
        targets,
        hostname,
        well_known_ca,
        ancestors,
        ..
    } = &d.body
    else {
        panic!("not a policy body")
    };
    assert_eq!(targets[0].namespace.as_deref(), Some("payments"));
    assert_eq!(hostname, "gateway.example.com");
    assert_eq!(well_known_ca.as_deref(), Some("System"));
    assert_eq!(ancestors[0].ancestor.name.as_deref(), Some("edge"));
}

#[test]
fn gateway_class_reads_controller_and_accepted() {
    // derived: GatewayClass.spec.controllerName and description; status.conditions Accepted.
    let v = json!({
        "metadata": {"name": "edge-example"},
        "spec": {"controllerName": "example.com/gateway-controller", "description": "Shared edge"},
        "status": {"conditions": [{"type": "Accepted", "status": "False", "reason": "InvalidParameters"}]}
    });
    let d = parse(GatewayKind::GatewayClass, &v);
    assert_eq!(d.row.namespace, None);
    assert_eq!(
        d.row.health,
        Health::Failing {
            condition: "Accepted".to_owned(),
            reason: "InvalidParameters".to_owned()
        }
    );
}

#[test]
fn an_object_with_no_name_or_a_bad_timestamp_is_an_error() {
    // derived: metadata.name is required on every object; a creationTimestamp that is not
    // RFC 3339 cannot be shown exactly, so the read fails instead of guessing (rule A1).
    assert!(parse_object(GatewayKind::Gateway, &json!({"metadata": {}})).is_err());
    let bad =
        json!({"metadata": {"name": "x", "namespace": "n", "creationTimestamp": "yesterday"}});
    assert!(parse_object(GatewayKind::Gateway, &bad).is_err());
}

#[test]
fn a_listener_with_no_port_shows_none_never_zero() {
    // derived: Listener.port is required by the API; if an object lacks it we show that it is
    // absent rather than invent 0 (rule A1).
    let v = json!({
        "metadata": {"name": "edge", "namespace": "payments"},
        "spec": {"gatewayClassName": "c", "listeners": [{"name": "a", "protocol": "HTTP"}]}
    });
    let d = parse(GatewayKind::Gateway, &v);
    let GatewayBody::Gateway { listeners, .. } = &d.body else {
        panic!("not a gateway body")
    };
    assert_eq!(listeners[0].port, None);
}

#[test]
fn each_controllers_status_for_one_parent_ref_is_kept() {
    // derived: HTTPRoute.status.parents[] holds one entry per (parentRef, controllerName); two
    // controllers may both write status for the same parentRef, and neither is dropped.
    let v = json!({
        "metadata": {"name": "api", "namespace": "payments"},
        "spec": {"parentRefs": [{"name": "edge"}], "rules": []},
        "status": {"parents": [
            {"parentRef": {"name": "edge"}, "controllerName": "example.com/one",
             "conditions": [{"type": "Accepted", "status": "True", "reason": "Accepted"},
                            {"type": "ResolvedRefs", "status": "True", "reason": "ResolvedRefs"}]},
            {"parentRef": {"name": "edge"}, "controllerName": "example.com/two",
             "conditions": [{"type": "Accepted", "status": "False", "reason": "NotAllowed"}]}
        ]}
    });
    let d = parse(GatewayKind::HttpRoute, &v);
    let GatewayBody::Route { parents, .. } = &d.body else {
        panic!("not a route body")
    };
    let controllers: Vec<&str> = parents.iter().map(|p| p.controller.as_str()).collect();
    assert_eq!(controllers, vec!["example.com/one", "example.com/two"]);
    assert!(matches!(d.row.health, Health::Failing { .. }));
}
