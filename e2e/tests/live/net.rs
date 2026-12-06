//! Wave 13 (13a): Gateway API and admission reads against a real cluster. Expected values are
//! derived from `e2e/scenario/21-net.yaml` (hand-written minimal Gateway API CRDs and
//! non-blocking admission objects) and the Gateway API and admissionregistration references
//! read in part on 2026-11-30 (see the pending lines in the parser tests). Status is written by the test through the status subresource, standing in
//! for a controller (controller effects stay `pending`, decision P3).

use kubecortex_core::{
    AdmissionBody, AdmissionKind, ClientTarget, CondState, FailurePolicy, GatewayBody, GatewayKind,
    Health, KindServed, Known, QueryResult, ReferenceStatus, ValidationAction,
};
use kubecortex_e2e::scenario::NET;
use kubecortex_e2e::{Harness, await_ticket, text_of};

fn value<T: std::fmt::Debug>(r: QueryResult<T>) -> T {
    match r {
        QueryResult::Value(s) => s.value,
        other => panic!("expected a value: {other:?}"),
    }
}

#[test]
fn the_hand_written_crds_are_served_and_other_gateway_kinds_are_not_installed() {
    // derived: 21-net.yaml defines GatewayClass, Gateway and HTTPRoute at v1 only. Every other
    // kind of the group has no CRD, so discovery lists nothing for it: NotInstalled naming the
    // group and kind (rule A1).
    let h = Harness::connect();
    let kinds = value(await_ticket(h.api.gateway_kinds(&h.context)));
    let served = |k: GatewayKind| {
        kinds
            .iter()
            .find(|s| s.kind == k)
            .expect("kind listed")
            .served
            .clone()
    };
    for k in [
        GatewayKind::GatewayClass,
        GatewayKind::Gateway,
        GatewayKind::HttpRoute,
    ] {
        assert_eq!(served(k).version(), Some("v1"), "{k:?}");
    }
    assert_eq!(
        served(GatewayKind::TlsRoute),
        KindServed::NotInstalled {
            group: "gateway.networking.k8s.io".to_owned(),
            kind: "TLSRoute".to_owned()
        }
    );
    match await_ticket(
        h.api
            .gateway_list(&h.context, GatewayKind::TcpRoute, Harness::all()),
    ) {
        QueryResult::Unsupported { reason } => {
            assert!(
                reason.contains("TCPRoute") && reason.contains("gateway.networking.k8s.io"),
                "{reason}"
            );
        }
        other => panic!("expected Unsupported: {other:?}"),
    }
}

#[test]
fn a_gateway_shows_listeners_with_attached_counts_from_status() {
    // derived: the Gateway in 21-net.yaml has listeners web (HTTP 80) and secure (HTTPS 443,
    // Terminate, routes from Selector). The test writes status the way a controller would:
    // web attachedRoutes 1, secure none reported; Accepted and Programmed True. A listener with
    // no status has no count (None), never 0.
    let h = Harness::connect();
    let patch = r#"{"status":{"addresses":[{"type":"IPAddress","value":"10.0.0.7"}],
        "conditions":[{"type":"Accepted","status":"True","reason":"Accepted","lastTransitionTime":"2026-11-30T00:00:00Z","message":"ok"},
                      {"type":"Programmed","status":"True","reason":"Programmed","lastTransitionTime":"2026-11-30T00:00:00Z","message":"ok"}],
        "listeners":[{"name":"web","attachedRoutes":1,"supportedKinds":[{"kind":"HTTPRoute"}],"conditions":[]}]}}"#;
    let out = h.kubectl(&[
        "-n",
        NET,
        "patch",
        "gateway",
        "edge",
        "--subresource=status",
        "--type=merge",
        "-p",
        patch,
    ]);
    assert!(out.status.success(), "{}", text_of(&out));

    let d = value(await_ticket(h.api.gateway_detail(
        &h.context,
        GatewayKind::Gateway,
        Some(NET),
        "edge",
    )));
    assert_eq!(d.row.health, Health::Healthy);
    let GatewayBody::Gateway {
        class,
        listeners,
        addresses,
    } = d.body
    else {
        panic!("not a gateway")
    };
    assert_eq!(class, "net-e2e-class");
    assert_eq!(addresses, vec!["10.0.0.7"]);
    assert_eq!(
        (
            listeners[0].name.as_str(),
            listeners[0].port,
            listeners[0].attached_routes
        ),
        ("web", Some(80), Some(1))
    );
    assert_eq!(listeners[1].name, "secure");
    assert_eq!(listeners[1].attached_routes, None);
    assert!(matches!(
        listeners[1].tls_mode,
        Some(Known::Value(kubecortex_core::TlsMode::Terminate))
    ));
    assert!(matches!(
        listeners[1].allowed_from,
        Known::Value(kubecortex_core::AllowedFrom::Selector)
    ));
    assert_eq!(d.conditions[0].status, Known::Value(CondState::True));

    let rows = value(await_ticket(h.api.gateway_list(
        &h.context,
        GatewayKind::Gateway,
        Harness::ns(NET),
    )));
    assert_eq!(rows.len(), 1);
    let classes = value(await_ticket(h.api.gateway_list(
        &h.context,
        GatewayKind::GatewayClass,
        Harness::ns("ignored"),
    )));
    assert!(
        classes.iter().any(|c| c.name == "net-e2e-class"),
        "a cluster-scoped kind ignores the namespace"
    );
}

#[test]
fn a_service_lists_its_routes_from_backend_refs() {
    // derived: the HTTPRoute `shop` has backendRefs shop-web:8080 (weight 7) and shop-canary:8080
    // (weight default 1) in its own namespace, so each Service has this one route, same
    // namespace, no grant needed; a Service nobody refers to has none.
    let h = Harness::connect();
    let found = value(await_ticket(
        h.api.service_routes(&h.context, NET, "shop-web"),
    ));
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].name.as_str(), found[0].weight, found[0].port),
        ("shop", 7, Some(8080))
    );
    assert_eq!(found[0].reference, ReferenceStatus::SameNamespace);
    assert_eq!(found[0].hostnames, vec!["shop.example.com"]);
    let canary = value(await_ticket(h.api.service_routes(
        &h.context,
        NET,
        "shop-canary",
    )));
    assert_eq!(canary[0].weight, 1);
    assert!(
        value(await_ticket(
            h.api.service_routes(&h.context, NET, "nobody")
        ))
        .is_empty()
    );
}

#[test]
fn the_webhook_configuration_reads_back_with_its_selectors_and_missing_service() {
    // derived: 21-net.yaml's ValidatingWebhookConfiguration has one webhook: failurePolicy
    // Ignore, matchPolicy Equivalent, timeoutSeconds 3, service net-e2e/absent-hook port 8443
    // path /validate (a Service that does not exist: the app shows the reference as written),
    // namespaceSelector and objectSelector by label, one rule on leases CREATE.
    let h = Harness::connect();
    let rows = value(await_ticket(
        h.api
            .admission_list(&h.context, AdmissionKind::ValidatingWebhook),
    ));
    assert!(rows.iter().any(|r| r.name == "kubecortex-e2e-net-hook"));
    let d = value(await_ticket(h.api.admission_detail(
        &h.context,
        AdmissionKind::ValidatingWebhook,
        "kubecortex-e2e-net-hook",
    )));
    let AdmissionBody::Webhooks(hooks) = d.body else {
        panic!("not webhooks")
    };
    let w = &hooks[0];
    assert_eq!(w.name, "check.kubecortex-e2e.example.com");
    assert_eq!(w.failure_policy, Known::Value(FailurePolicy::Ignore));
    assert_eq!(w.timeout_seconds, 3);
    assert_eq!(
        w.target,
        ClientTarget::Service {
            namespace: NET.to_owned(),
            name: "absent-hook".to_owned(),
            path: Some("/validate".to_owned()),
            port: 8443
        }
    );
    assert_eq!(
        w.namespace_selector
            .match_labels
            .get("kubecortex-e2e-net")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        w.object_selector
            .match_labels
            .get("kubecortex-e2e-never")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(w.rules[0].resources, vec!["leases"]);
}

#[test]
fn the_admission_policy_and_binding_read_back_with_cel_as_text() {
    // derived: 21-net.yaml's ValidatingAdmissionPolicy has failurePolicy Fail, one rule
    // (configmaps CREATE and UPDATE), one validation whose CEL text and message are written
    // there; its binding names the policy and only audits (validationActions [Audit]).
    let h = Harness::connect();
    let d = value(await_ticket(h.api.admission_detail(
        &h.context,
        AdmissionKind::ValidatingPolicy,
        "kubecortex-e2e-net-policy",
    )));
    let AdmissionBody::ValidatingPolicy {
        validations,
        failure_policy,
        constraints,
        ..
    } = d.body
    else {
        panic!("not a policy")
    };
    assert_eq!(failure_policy, Known::Value(FailurePolicy::Fail));
    assert_eq!(validations[0].expression, "has(object.data) || true");
    assert_eq!(
        validations[0].message.as_deref(),
        Some("e2e policy: always passes")
    );
    assert_eq!(constraints.resource_rules[0].resources, vec!["configmaps"]);
    let b = value(await_ticket(h.api.admission_detail(
        &h.context,
        AdmissionKind::ValidatingPolicyBinding,
        "kubecortex-e2e-net-binding",
    )));
    let AdmissionBody::ValidatingBinding {
        policy, actions, ..
    } = b.body
    else {
        panic!("not a binding")
    };
    assert_eq!(policy, "kubecortex-e2e-net-policy");
    assert_eq!(actions, vec![Known::Value(ValidationAction::Audit)]);
}

#[test]
fn mutating_admission_policy_presence_is_reported_either_way_never_guessed() {
    // derived: the plan says MutatingAdmissionPolicy is absent on kind 1.30 and served (alpha or
    // beta) on newer servers, so the test accepts either, but requires that an absent kind names
    // the group and kind and that a list agrees with the presence answer (rule A1).
    let h = Harness::connect();
    let kinds = value(await_ticket(h.api.admission_kinds(&h.context)));
    let state = kinds
        .iter()
        .find(|s| s.kind == AdmissionKind::MutatingPolicy)
        .expect("listed")
        .served
        .clone();
    let list = await_ticket(
        h.api
            .admission_list(&h.context, AdmissionKind::MutatingPolicy),
    );
    match (state, list) {
        (KindServed::NotInstalled { group, kind }, QueryResult::Unsupported { reason }) => {
            assert_eq!(
                (group.as_str(), kind.as_str()),
                ("admissionregistration.k8s.io", "MutatingAdmissionPolicy")
            );
            assert!(reason.contains("MutatingAdmissionPolicy"), "{reason}");
        }
        (KindServed::Served { .. }, QueryResult::Value(_)) => {}
        (state, list) => panic!("presence {state:?} disagrees with the list {list:?}"),
    }
}
