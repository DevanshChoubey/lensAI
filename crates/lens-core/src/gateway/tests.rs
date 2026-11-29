// Provenance: `derived` from the Gateway API reference, fetched 2026-11-30 from gateway-api.sigs.k8s.io/reference/api-spec/main/spec/ (read:
// characters 0 to 300000 of 338458 only): ParentReference group/kind/namespace defaults,
// ListenerStatus, RouteParentStatus, ReferenceGrant from/to, PolicyStatus ancestors. NOT read
// from the reference: BackendObjectReference defaults (group empty, kind Service), the BackendRef
// weight default, the BackendTLSPolicy fields. Tests relying on those say `pending:` inside.
// The reasoning is written in each test.

use super::*;

fn cond(kind: &str, status: &str, reason: &str) -> GwCondition {
    GwCondition {
        kind: kind.to_owned(),
        status: CondState::parse("condition status", status),
        reason: reason.to_owned(),
        message: String::new(),
    }
}

fn svc(ns: &str, name: &str, port: i64) -> GwRef {
    GwRef {
        group: String::new(),
        kind: "Service".to_owned(),
        namespace: Some(ns.to_owned()),
        name: Some(name.to_owned()),
        section: None,
        port: Some(port),
    }
}

fn route_detail(
    kind: GatewayKind,
    ns: &str,
    name: &str,
    backends: Vec<(GwRef, i64)>,
) -> GatewayDetail {
    GatewayDetail {
        row: GatewayRow {
            kind,
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            created: None,
            health: Health::NoStatus,
            facts: GatewayFacts::Route {
                hostnames: Vec::new(),
                parents: 0,
                backends: 0,
            },
        },
        conditions: Vec::new(),
        body: GatewayBody::Route {
            hostnames: vec!["shop.example.com".to_owned()],
            parents: Vec::new(),
            rules: vec![RuleView {
                backends: backends
                    .into_iter()
                    .map(|(target, weight)| BackendView { target, weight })
                    .collect(),
            }],
        },
    }
}

fn grant(ns: &str, from: Vec<GrantFrom>, to: Vec<GrantTo>) -> GatewayDetail {
    GatewayDetail {
        row: GatewayRow {
            kind: GatewayKind::ReferenceGrant,
            namespace: Some(ns.to_owned()),
            name: "g".to_owned(),
            created: None,
            health: Health::NoStatus,
            facts: GatewayFacts::Grant { from: 0, to: 0 },
        },
        conditions: Vec::new(),
        body: GatewayBody::Grant { from, to },
    }
}

fn from_http(ns: &str) -> GrantFrom {
    GrantFrom {
        group: GATEWAY_GROUP.to_owned(),
        kind: "HTTPRoute".to_owned(),
        namespace: ns.to_owned(),
    }
}

fn to_service(name: Option<&str>) -> GrantTo {
    GrantTo {
        group: String::new(),
        kind: "Service".to_owned(),
        name: name.map(str::to_owned),
    }
}

#[test]
fn kind_identities_follow_the_reference() {
    // derived: the reference's Resource Types list names GatewayClass, Gateway, HTTPRoute,
    // GRPCRoute, TLSRoute, TCPRoute, ReferenceGrant and BackendTLSPolicy in group
    // gateway.networking.k8s.io; plurals are the lower-cased CRD names (backendtlspolicies,
    // gatewayclasses); only GatewayClass is cluster-scoped.
    assert_eq!(GATEWAY_GROUP, "gateway.networking.k8s.io");
    assert_eq!(GatewayKind::HttpRoute.kind_name(), "HTTPRoute");
    assert_eq!(GatewayKind::HttpRoute.plural(), "httproutes");
    assert_eq!(GatewayKind::GatewayClass.plural(), "gatewayclasses");
    assert_eq!(GatewayKind::BackendTlsPolicy.plural(), "backendtlspolicies");
    assert!(!GatewayKind::GatewayClass.namespaced());
    assert_eq!(
        GatewayKind::ALL.iter().filter(|k| !k.namespaced()).count(),
        1
    );
    assert_eq!(GatewayKind::ALL.iter().filter(|k| k.is_route()).count(), 4);
}

#[test]
fn no_served_version_is_not_installed_naming_group_and_kind() {
    // derived: discovery lists no resource of the group when its CRD is absent, so the served
    // list is empty and the answer names what was looked for (rule A1).
    let state = GatewayKind::TlsRoute.served(&[]);
    assert_eq!(
        state,
        KindServed::NotInstalled {
            group: "gateway.networking.k8s.io".to_owned(),
            kind: "TLSRoute".to_owned()
        }
    );
    let reason = state.unsupported_reason().unwrap_or_default();
    assert!(
        reason.contains("TLSRoute") && reason.contains("gateway.networking.k8s.io"),
        "{reason}"
    );
}

#[test]
fn the_preferred_known_version_is_read() {
    // derived: the reference documents HTTPRoute at v1 and v1beta1, TLSRoute at v1, v1alpha3 and
    // v1alpha2, ReferenceGrant at v1, v1beta1, v1alpha2, BackendTLSPolicy at v1 and v1alpha3.
    // A server serving two versions is read at the newest the app knows.
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        GatewayKind::HttpRoute
            .served(&s(&["v1beta1", "v1"]))
            .version(),
        Some("v1")
    );
    assert_eq!(
        GatewayKind::HttpRoute.served(&s(&["v1beta1"])).version(),
        Some("v1beta1")
    );
    assert_eq!(
        GatewayKind::TlsRoute
            .served(&s(&["v1alpha2", "v1alpha3"]))
            .version(),
        Some("v1alpha3")
    );
    assert_eq!(
        GatewayKind::BackendTlsPolicy
            .served(&s(&["v1alpha3"]))
            .version(),
        Some("v1alpha3")
    );
    assert_eq!(
        GatewayKind::ReferenceGrant
            .served(&s(&["v1beta1"]))
            .version(),
        Some("v1beta1")
    );
}

#[test]
fn a_served_version_the_app_does_not_parse_is_unsupported_not_absent() {
    // derived: a CRD serving only a version outside the documented list is present, so
    // "not installed" would be wrong (rule A1).
    let state = GatewayKind::GrpcRoute.served(&["v2".to_owned()]);
    assert_eq!(
        state,
        KindServed::UnsupportedVersion {
            served: vec!["v2".to_owned()],
            known: vec!["v1".to_owned(), "v1alpha2".to_owned()],
        }
    );
}

#[test]
fn health_follows_the_required_conditions() {
    // derived: the reference says a Gateway is usable when Accepted and Programmed are True; a
    // route parent when Accepted and ResolvedRefs are True. False wins over Unknown or absent.
    let ok = [
        cond("Accepted", "True", "Accepted"),
        cond("Programmed", "True", "Programmed"),
    ];
    assert_eq!(health_of(&["Accepted", "Programmed"], &ok), Health::Healthy);
    let failing = [
        cond("Accepted", "True", "Accepted"),
        cond("Programmed", "False", "AddressNotAssigned"),
    ];
    assert_eq!(
        health_of(&["Accepted", "Programmed"], &failing),
        Health::Failing {
            condition: "Programmed".to_owned(),
            reason: "AddressNotAssigned".to_owned()
        }
    );
    let waiting = [cond("Accepted", "True", "Accepted")];
    assert_eq!(
        health_of(&["Accepted", "Programmed"], &waiting),
        Health::Pending {
            condition: "Programmed".to_owned()
        }
    );
    let unknown = [cond("Accepted", "Unknown", "Pending")];
    assert_eq!(
        health_of(&["Accepted"], &unknown),
        Health::Pending {
            condition: "Accepted".to_owned()
        }
    );
    assert_eq!(health_of(&["Accepted"], &[]), Health::NoStatus);
}

#[test]
fn an_unknown_condition_status_is_unsupported_never_mapped() {
    // derived: Kubernetes conditions have status True, False or Unknown only. Anything else is
    // not one of them and must not be read as the nearest (rule A3); the reason string stays
    // verbatim.
    let c = cond("Accepted", "Maybe", "WeirdReason");
    assert_eq!(
        c.status,
        Known::Unsupported {
            reason: "unknown condition status 'Maybe'".to_owned()
        }
    );
    assert_eq!(c.reason, "WeirdReason");
    assert!(matches!(
        health_of(&["Accepted"], &[c]),
        Health::Unsupported { .. }
    ));
}

#[test]
fn route_health_is_the_worst_parent() {
    // derived: a route attached to two parents is only as healthy as its worst parent; a parent
    // the controller has not written status for does not count as healthy.
    let healthy = ParentView {
        parent: svc("a", "b", 1),
        controller: String::new(),
        conditions: vec![
            cond("Accepted", "True", ""),
            cond("ResolvedRefs", "True", ""),
        ],
    };
    let bad = ParentView {
        conditions: vec![
            cond("Accepted", "True", ""),
            cond("ResolvedRefs", "False", "RefNotPermitted"),
        ],
        ..healthy.clone()
    };
    let silent = ParentView {
        conditions: Vec::new(),
        ..healthy.clone()
    };
    // Healthy is claimed only when every parent said so: one silent parent leaves it unknown.
    assert_eq!(
        route_health(&[healthy.clone(), silent.clone()]),
        Health::NoStatus
    );
    assert_eq!(
        route_health(std::slice::from_ref(&healthy)),
        Health::Healthy
    );
    assert!(matches!(
        route_health(&[healthy, bad, silent.clone()]),
        Health::Failing { .. }
    ));
    assert_eq!(route_health(&[silent]), Health::NoStatus);
}

#[test]
fn same_namespace_backend_needs_no_grant() {
    // derived: the reference says a ReferenceGrant is required only for a reference to another
    // namespace.
    let r = route_detail(
        GatewayKind::HttpRoute,
        "checkout",
        "web",
        vec![(svc("checkout", "web", 8080), 3)],
    );
    let found = service_routes("checkout", "web", &[r], &[]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].reference, ReferenceStatus::SameNamespace);
    assert_eq!(found[0].weight, 3);
    assert_eq!(found[0].port, Some(8080));
}

#[test]
fn cross_namespace_backend_is_granted_only_by_a_matching_grant() {
    // derived: "a ReferenceGrant object is required in the referent namespace" and its from
    // lists the referring group, kind and namespace while to lists the referent group, kind and
    // optionally name. Each variation below breaks exactly one of those and must not grant.
    let r = route_detail(
        GatewayKind::HttpRoute,
        "checkout",
        "web",
        vec![(svc("payments", "gateway", 80), 1)],
    );
    let routes = [r];
    let status = |grants: &[GatewayDetail]| {
        service_routes("payments", "gateway", &routes, grants)[0].reference
    };

    assert_eq!(status(&[]), ReferenceStatus::NotGranted);
    let good = grant(
        "payments",
        vec![from_http("checkout")],
        vec![to_service(Some("gateway"))],
    );
    assert_eq!(
        status(std::slice::from_ref(&good)),
        ReferenceStatus::Granted
    );
    let any_name = grant(
        "payments",
        vec![from_http("checkout")],
        vec![to_service(None)],
    );
    assert_eq!(status(&[any_name]), ReferenceStatus::Granted);

    let wrong_ns = grant("other", vec![from_http("checkout")], vec![to_service(None)]);
    let wrong_from_ns = grant("payments", vec![from_http("shop")], vec![to_service(None)]);
    let wrong_kind = grant(
        "payments",
        vec![GrantFrom {
            kind: "GRPCRoute".to_owned(),
            ..from_http("checkout")
        }],
        vec![to_service(None)],
    );
    let wrong_name = grant(
        "payments",
        vec![from_http("checkout")],
        vec![to_service(Some("other"))],
    );
    for bad in [wrong_ns, wrong_from_ns, wrong_kind, wrong_name] {
        assert_eq!(status(&[bad]), ReferenceStatus::NotGranted);
    }
}

#[test]
fn only_service_backends_with_that_name_and_namespace_count_and_output_is_sorted() {
    // pending: the backendRef group/kind defaults it relies on were not confirmed in the pages read.
    // derived: a backendRef defaults to group "" and kind Service; a ref of another kind or
    // name is not this Service. Output order is by namespace, kind, name (rule A7).
    let other_kind = GwRef {
        kind: "Bucket".to_owned(),
        group: "example.com".to_owned(),
        ..svc("a", "web", 1)
    };
    let b = route_detail(
        GatewayKind::HttpRoute,
        "b",
        "z",
        vec![(svc("a", "web", 80), 1)],
    );
    let a = route_detail(
        GatewayKind::GrpcRoute,
        "a",
        "y",
        vec![
            (svc("a", "web", 80), 1),
            (other_kind, 1),
            (svc("a", "db", 80), 1),
        ],
    );
    let a2 = route_detail(
        GatewayKind::HttpRoute,
        "a",
        "x",
        vec![(svc("a", "web", 81), 1)],
    );
    let g = grant("a", vec![from_http("b")], vec![to_service(None)]);
    let found = service_routes("a", "web", &[b, a, a2], &[g]);
    let names: Vec<_> = found
        .iter()
        .map(|r| (r.namespace.as_str(), r.kind, r.name.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("a", GatewayKind::HttpRoute, "x"),
            ("a", GatewayKind::GrpcRoute, "y"),
            ("b", GatewayKind::HttpRoute, "z"),
        ]
    );
    assert_eq!(found[2].reference, ReferenceStatus::Granted);
}
