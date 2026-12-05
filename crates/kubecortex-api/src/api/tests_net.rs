// Fixture-backed tests of the Gateway API and admission reads through `Api` (Wave 13, 13a).
// Expected values are derived by hand from the fixture's scenario (`fixture_backend/net.rs`,
// a hand-written scenario; the references were read only in part on 2026-11-30, see the
// provenance headers of the parser tests): the
// `staging-eu` cluster has Gateway API installed without `TLSRoute` and `TCPRoute`, and no
// `MutatingAdmissionPolicy`; `kind-dev` has neither Gateway API nor admission objects.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::{api_over, wait_ticket};
use crate::FixtureBackend;
use kubecortex_core::{
    AdmissionBody, AdmissionKind, ContextId, GatewayBody, GatewayKind, Health, KindServed,
    NamespaceScope, QueryResult, ReferenceStatus,
};
use std::sync::Arc;
use std::time::Duration;

fn demo_api() -> Api {
    api_over(Arc::new(FixtureBackend::demo_dropping_after(
        Duration::from_hours(1),
    )))
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn value<T>(r: QueryResult<T>) -> T {
    match r {
        QueryResult::Value(s) => s.value,
        QueryResult::Unsupported { reason } => panic!("unsupported: {reason}"),
        QueryResult::Error(e) => panic!("error: {}", e.message),
    }
}

#[test]
fn presence_names_the_group_and_kind_that_is_not_installed() {
    // derived: the scenario serves TLSRoute and TCPRoute at no version.
    let api = demo_api();
    let kinds = value(wait_ticket(api.gateway_kinds(&ctx("staging-eu"))));
    let tls = kinds
        .iter()
        .find(|k| k.kind == GatewayKind::TlsRoute)
        .expect("TLSRoute listed");
    assert_eq!(
        tls.served,
        KindServed::NotInstalled {
            group: "gateway.networking.k8s.io".to_owned(),
            kind: "TLSRoute".to_owned()
        }
    );
    let grant = kinds
        .iter()
        .find(|k| k.kind == GatewayKind::ReferenceGrant)
        .expect("listed");
    assert_eq!(grant.served.version(), Some("v1beta1"));
    assert_eq!(kinds.len(), 8);
}

#[test]
fn a_kind_not_served_is_unsupported_with_group_and_kind_not_an_empty_list() {
    // derived: rule A1. kind-dev serves no Gateway API kind; staging-eu does not serve TCPRoute.
    let api = demo_api();
    for (context, kind) in [
        ("kind-dev", GatewayKind::HttpRoute),
        ("staging-eu", GatewayKind::TcpRoute),
    ] {
        match wait_ticket(api.gateway_list(&ctx(context), kind, NamespaceScope::All)) {
            QueryResult::Unsupported { reason } => {
                assert!(
                    reason.contains(kind.kind_name())
                        && reason.contains("gateway.networking.k8s.io"),
                    "{reason}"
                );
            }
            other @ (QueryResult::Value(_) | QueryResult::Error(_)) => {
                panic!("expected Unsupported, got {other:?}")
            }
        }
    }
}

#[test]
fn gateways_list_with_listener_totals_and_health() {
    // derived from the scenario: payments/edge has listeners https (2 attached) and http (0),
    // Accepted and Programmed True; checkout/public has Programmed False (AddressNotAssigned).
    let api = demo_api();
    let rows = value(wait_ticket(api.gateway_list(
        &ctx("staging-eu"),
        GatewayKind::Gateway,
        NamespaceScope::All,
    )));
    let names: Vec<_> = rows
        .iter()
        .map(|r| (r.namespace.as_deref(), r.name.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![(Some("checkout"), "public"), (Some("payments"), "edge")]
    );
    assert_eq!(rows[1].health, Health::Healthy);
    assert_eq!(
        rows[0].health,
        Health::Failing {
            condition: "Programmed".to_owned(),
            reason: "AddressNotAssigned".to_owned()
        }
    );
    let one = value(wait_ticket(api.gateway_list(
        &ctx("staging-eu"),
        GatewayKind::Gateway,
        NamespaceScope::One("payments".to_owned()),
    )));
    assert_eq!(one.len(), 1);
}

#[test]
fn gateway_detail_has_listeners_with_attached_counts() {
    // derived from the scenario: two listeners, 443 https with 2 attached routes.
    let api = demo_api();
    let d = value(wait_ticket(api.gateway_detail(
        &ctx("staging-eu"),
        GatewayKind::Gateway,
        Some("payments"),
        "edge",
    )));
    let GatewayBody::Gateway {
        listeners,
        addresses,
        ..
    } = d.body
    else {
        panic!("not a gateway")
    };
    assert_eq!(listeners.len(), 2);
    assert_eq!(
        (listeners[0].port, listeners[0].attached_routes),
        (Some(443), Some(2))
    );
    assert_eq!(addresses, vec!["10.0.4.20"]);
}

#[test]
fn service_routes_come_from_backend_refs_and_grants() {
    // derived from the scenario: payments/payments-gateway is the backend of HTTPRoute
    // payments/api (same namespace, weight 90) and of HTTPRoute checkout/web (cross-namespace,
    // allowed by ReferenceGrant payments/allow-checkout, which lists HTTPRoute from checkout).
    // GRPCRoute checkout/ledger-rpc refers to ledger-sync/ledger-sync with no grant.
    let api = demo_api();
    let found = value(wait_ticket(api.service_routes(
        &ctx("staging-eu"),
        "payments",
        "payments-gateway",
    )));
    let got: Vec<_> = found
        .iter()
        .map(|r| (r.namespace.as_str(), r.name.as_str(), r.weight, r.reference))
        .collect();
    assert_eq!(
        got,
        vec![
            ("checkout", "web", 1, ReferenceStatus::Granted),
            ("payments", "api", 90, ReferenceStatus::SameNamespace),
        ]
    );
    let ledger = value(wait_ticket(api.service_routes(
        &ctx("staging-eu"),
        "ledger-sync",
        "ledger-sync",
    )));
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].reference, ReferenceStatus::NotGranted);
    assert!(matches!(ledger[0].health, Health::Failing { .. }));
    assert!(matches!(
        wait_ticket(api.service_routes(&ctx("kind-dev"), "payments", "payments-gateway")),
        QueryResult::Unsupported { .. }
    ));
}

#[test]
fn admission_presence_lists_validating_policy_and_not_the_mutating_one() {
    // derived: the plan says MutatingAdmissionPolicy is absent on kind 1.30; the scenario serves
    // the four older kinds at v1.
    let api = demo_api();
    let kinds = value(wait_ticket(api.admission_kinds(&ctx("staging-eu"))));
    let served = |k: AdmissionKind| {
        kinds
            .iter()
            .find(|s| s.kind == k)
            .expect("listed")
            .served
            .clone()
    };
    assert_eq!(
        served(AdmissionKind::ValidatingPolicy).version(),
        Some("v1")
    );
    assert!(matches!(
        served(AdmissionKind::MutatingPolicy),
        KindServed::NotInstalled { .. }
    ));
    match wait_ticket(api.admission_list(&ctx("staging-eu"), AdmissionKind::MutatingPolicy)) {
        QueryResult::Unsupported { reason } => {
            assert!(
                reason.contains("MutatingAdmissionPolicy")
                    && reason.contains("admissionregistration.k8s.io"),
                "{reason}"
            );
        }
        other @ (QueryResult::Value(_) | QueryResult::Error(_)) => {
            panic!("expected Unsupported, got {other:?}")
        }
    }
}

#[test]
fn webhook_policy_and_binding_details() {
    // derived from the scenario: images.policy.example.com is fail-closed (Fail) and calls the
    // Service policy/image-policy; sidecar.example.com ignores failures and calls a URL.
    let api = demo_api();
    let rows = value(wait_ticket(
        api.admission_list(&ctx("staging-eu"), AdmissionKind::ValidatingWebhook),
    ));
    assert_eq!(rows.len(), 1);
    let d = value(wait_ticket(api.admission_detail(
        &ctx("staging-eu"),
        AdmissionKind::ValidatingPolicy,
        "require-owner-label",
    )));
    let AdmissionBody::ValidatingPolicy { validations, .. } = d.body else {
        panic!("not a policy")
    };
    assert_eq!(
        validations[0].message.as_deref(),
        Some("every Deployment needs an owner label")
    );
    let b = value(wait_ticket(api.admission_list(
        &ctx("staging-eu"),
        AdmissionKind::ValidatingPolicyBinding,
    )));
    assert_eq!(b.len(), 1);
    assert!(matches!(
        wait_ticket(api.admission_detail(
            &ctx("staging-eu"),
            AdmissionKind::ValidatingWebhook,
            "nope"
        )),
        QueryResult::Error(_)
    ));
}
