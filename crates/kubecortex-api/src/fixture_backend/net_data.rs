//! Fictional Wave 13 (13a) data for `staging-eu` (rule E7): Gateway API and admission objects in
//! the `payments` and `checkout` namespaces, hostnames under `example.com`.

use super::fixture_epoch;
use super::net::NetScenario;
use kubecortex_core::{
    AdmissionBody, AdmissionDetail, AdmissionFacts, AdmissionKind, AdmissionKindState,
    AdmissionRow, AdmissionRule, AllowedFrom, AncestorView, BackendView, ClientTarget, CondState,
    FailurePolicy, GATEWAY_GROUP, GatewayBody, GatewayDetail, GatewayFacts, GatewayKind,
    GatewayKindState, GatewayRow, GrantFrom, GrantTo, GwCondition, GwRef, Known, ListenerView,
    MatchPolicy, MatchView, NamedExpression, Operation, ParentView, ReinvocationPolicy, RuleScope,
    RuleView, SelectorOp, SelectorRequirement, SelectorView, SideEffects, TlsMode,
    ValidationAction, ValidationView, WebhookView, health_of, route_health, worst_health,
};
use std::collections::BTreeMap;
use std::time::Duration;

fn cond(kind: &str, status: CondState, reason: &str, message: &str) -> GwCondition {
    GwCondition {
        kind: kind.to_owned(),
        status: Known::Value(status),
        reason: reason.to_owned(),
        message: message.to_owned(),
    }
}

fn r(group: &str, kind: &str, ns: Option<&str>, name: &str) -> GwRef {
    GwRef {
        group: group.to_owned(),
        kind: kind.to_owned(),
        namespace: ns.map(str::to_owned),
        name: Some(name.to_owned()),
        section: None,
        port: None,
    }
}

fn service(ns: &str, name: &str, port: i64) -> GwRef {
    GwRef {
        port: Some(port),
        ..r("", "Service", Some(ns), name)
    }
}

fn parent(ns: &str, name: &str, section: &str) -> GwRef {
    GwRef {
        section: Some(section.to_owned()),
        ..r(GATEWAY_GROUP, "Gateway", Some(ns), name)
    }
}

fn created(days: u64) -> std::time::SystemTime {
    fixture_epoch() - Duration::from_hours(24 * days)
}

fn ok_parent(p: GwRef) -> ParentView {
    ParentView {
        parent: p,
        controller: "example.com/gateway-controller".to_owned(),
        conditions: vec![
            cond("Accepted", CondState::True, "Accepted", "Route is accepted"),
            cond(
                "ResolvedRefs",
                CondState::True,
                "ResolvedRefs",
                "References resolved",
            ),
        ],
    }
}

fn route(
    kind: GatewayKind,
    ns: &str,
    name: &str,
    hosts: &[&str],
    parents: Vec<ParentView>,
    backends: Vec<(GwRef, i64)>,
) -> GatewayDetail {
    let hostnames: Vec<String> = hosts.iter().map(|h| (*h).to_owned()).collect();
    let backend_count = backends.len();
    let rules = vec![RuleView {
        backends: backends
            .into_iter()
            .map(|(target, weight)| BackendView { target, weight })
            .collect(),
    }];
    GatewayDetail {
        row: GatewayRow {
            kind,
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            created: Some(created(30)),
            health: route_health(&parents),
            facts: GatewayFacts::Route {
                hostnames: hostnames.clone(),
                parents: u32::try_from(parents.len()).unwrap_or(u32::MAX),
                backends: u32::try_from(backend_count).unwrap_or(u32::MAX),
            },
        },
        conditions: Vec::new(),
        body: GatewayBody::Route {
            hostnames,
            parents,
            rules,
        },
    }
}

fn listener(
    name: &str,
    port: i64,
    protocol: &str,
    host: Option<&str>,
    attached: i64,
    conds: Vec<GwCondition>,
) -> ListenerView {
    ListenerView {
        name: name.to_owned(),
        port: Some(port),
        protocol: protocol.to_owned(),
        hostname: host.map(str::to_owned),
        tls_mode: (protocol == "HTTPS").then_some(Known::Value(TlsMode::Terminate)),
        allowed_from: Known::Value(AllowedFrom::All),
        attached_routes: Some(attached),
        conditions: conds,
        supported_kinds: vec!["HTTPRoute".to_owned(), "GRPCRoute".to_owned()],
    }
}

fn gateway(
    ns: &str,
    name: &str,
    listeners: Vec<ListenerView>,
    addresses: &[&str],
    conds: Vec<GwCondition>,
) -> GatewayDetail {
    let attached = listeners
        .iter()
        .try_fold(0_i64, |s, l| Some(s + l.attached_routes?));
    let addresses: Vec<String> = addresses.iter().map(|a| (*a).to_owned()).collect();
    GatewayDetail {
        row: GatewayRow {
            kind: GatewayKind::Gateway,
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            created: Some(created(60)),
            health: health_of(&["Accepted", "Programmed"], &conds),
            facts: GatewayFacts::Gateway {
                class: "edge-example".to_owned(),
                listeners: u32::try_from(listeners.len()).unwrap_or(u32::MAX),
                attached_routes: attached,
                addresses: addresses.clone(),
            },
        },
        conditions: conds,
        body: GatewayBody::Gateway {
            class: "edge-example".to_owned(),
            listeners,
            addresses,
        },
    }
}

fn class_object() -> GatewayDetail {
    let class_conds = vec![cond(
        "Accepted",
        CondState::True,
        "Accepted",
        "Controller is ready",
    )];
    GatewayDetail {
        row: GatewayRow {
            kind: GatewayKind::GatewayClass,
            namespace: None,
            name: "edge-example".to_owned(),
            created: Some(created(120)),
            health: health_of(&["Accepted"], &class_conds),
            facts: GatewayFacts::Class {
                controller: "example.com/gateway-controller".to_owned(),
            },
        },
        conditions: class_conds,
        body: GatewayBody::Class {
            controller: "example.com/gateway-controller".to_owned(),
            description: Some("Shared edge for staging-eu".to_owned()),
        },
    }
}

fn gateways() -> Vec<GatewayDetail> {
    let edge = gateway(
        "payments",
        "edge",
        vec![
            listener(
                "https",
                443,
                "HTTPS",
                Some("pay.example.com"),
                2,
                vec![
                    cond("Accepted", CondState::True, "Accepted", ""),
                    cond("Programmed", CondState::True, "Programmed", ""),
                ],
            ),
            listener(
                "http",
                80,
                "HTTP",
                None,
                0,
                vec![cond("Accepted", CondState::True, "Accepted", "")],
            ),
        ],
        &["10.0.4.20"],
        vec![
            cond("Accepted", CondState::True, "Accepted", ""),
            cond("Programmed", CondState::True, "Programmed", ""),
        ],
    );
    let public = gateway(
        "checkout",
        "public",
        vec![listener(
            "web",
            8080,
            "HTTP",
            Some("shop.example.com"),
            1,
            vec![cond(
                "Programmed",
                CondState::False,
                "AddressNotAssigned",
                "no address yet",
            )],
        )],
        &[],
        vec![
            cond("Accepted", CondState::True, "Accepted", ""),
            cond(
                "Programmed",
                CondState::False,
                "AddressNotAssigned",
                "no address yet",
            ),
        ],
    );
    vec![edge, public]
}

fn routes() -> Vec<GatewayDetail> {
    let api = route(
        GatewayKind::HttpRoute,
        "payments",
        "api",
        &["pay.example.com"],
        vec![ok_parent(parent("payments", "edge", "https"))],
        vec![
            (service("payments", "payments-gateway", 8080), 90),
            (service("payments", "payments-gateway-canary", 8080), 10),
        ],
    );
    let web = route(
        GatewayKind::HttpRoute,
        "checkout",
        "web",
        &["shop.example.com"],
        vec![ok_parent(parent("checkout", "public", "web"))],
        vec![
            (service("checkout", "web", 8080), 1),
            (service("payments", "payments-gateway", 8080), 1),
        ],
    );
    let mut rpc_parent = ok_parent(parent("payments", "edge", "https"));
    rpc_parent.conditions = vec![
        cond("Accepted", CondState::True, "Accepted", "Route is accepted"),
        cond(
            "ResolvedRefs",
            CondState::False,
            "RefNotPermitted",
            "backend ref to ledger-sync is not permitted by any ReferenceGrant",
        ),
    ];
    let rpc = route(
        GatewayKind::GrpcRoute,
        "checkout",
        "ledger-rpc",
        &["rpc.example.com"],
        vec![rpc_parent],
        vec![(service("ledger-sync", "ledger-sync", 9090), 1)],
    );
    vec![api, web, rpc]
}

fn grant_object() -> GatewayDetail {
    GatewayDetail {
        row: GatewayRow {
            kind: GatewayKind::ReferenceGrant,
            namespace: Some("payments".to_owned()),
            name: "allow-checkout".to_owned(),
            created: Some(created(30)),
            health: kubecortex_core::Health::NoStatus,
            facts: GatewayFacts::Grant { from: 1, to: 1 },
        },
        conditions: Vec::new(),
        body: GatewayBody::Grant {
            from: vec![GrantFrom {
                group: GATEWAY_GROUP.to_owned(),
                kind: "HTTPRoute".to_owned(),
                namespace: "checkout".to_owned(),
            }],
            to: vec![GrantTo {
                group: String::new(),
                kind: "Service".to_owned(),
                name: Some("payments-gateway".to_owned()),
            }],
        },
    }
}

fn policy_object() -> GatewayDetail {
    let ancestors = vec![AncestorView {
        ancestor: parent("payments", "edge", "https"),
        controller: "example.com/gateway-controller".to_owned(),
        conditions: vec![cond("Accepted", CondState::True, "Accepted", "")],
    }];
    GatewayDetail {
        row: GatewayRow {
            kind: GatewayKind::BackendTlsPolicy,
            namespace: Some("payments".to_owned()),
            name: "gateway-tls".to_owned(),
            created: Some(created(20)),
            health: worst_health(
                &ancestors
                    .iter()
                    .map(|a| health_of(&["Accepted"], &a.conditions))
                    .collect::<Vec<_>>(),
            ),
            facts: GatewayFacts::BackendTls {
                targets: 1,
                hostname: "payments-gateway.payments.svc.example.com".to_owned(),
            },
        },
        conditions: Vec::new(),
        body: GatewayBody::BackendTls {
            targets: vec![r("", "Service", Some("payments"), "payments-gateway")],
            hostname: "payments-gateway.payments.svc.example.com".to_owned(),
            well_known_ca: Some("System".to_owned()),
            ca_refs: Vec::new(),
            ancestors,
        },
    }
}

fn gateway_objects() -> Vec<GatewayDetail> {
    let mut all = vec![class_object()];
    all.extend(gateways());
    all.extend(routes());
    all.push(grant_object());
    all.push(policy_object());
    all
}

fn gateway_states() -> Vec<GatewayKindState> {
    GatewayKind::ALL
        .into_iter()
        .map(|kind| GatewayKindState {
            kind,
            served: match kind {
                GatewayKind::TlsRoute | GatewayKind::TcpRoute => kind.served(&[]),
                GatewayKind::ReferenceGrant => kind.served(&["v1beta1".to_owned()]),
                GatewayKind::BackendTlsPolicy => kind.served(&["v1alpha3".to_owned()]),
                GatewayKind::GatewayClass
                | GatewayKind::Gateway
                | GatewayKind::HttpRoute
                | GatewayKind::GrpcRoute => kind.served(&["v1".to_owned()]),
            },
        })
        .collect()
}

fn pods_rule(ops: &[Operation]) -> AdmissionRule {
    AdmissionRule {
        operations: ops.iter().map(|o| Known::Value(*o)).collect(),
        api_groups: vec![String::new()],
        api_versions: vec!["v1".to_owned()],
        resources: vec!["pods".to_owned()],
        scope: Known::Value(RuleScope::Namespaced),
    }
}

fn webhook(name: &str, target: ClientTarget, fp: FailurePolicy, mutating: bool) -> WebhookView {
    WebhookView {
        name: name.to_owned(),
        target,
        has_ca_bundle: true,
        rules: vec![pods_rule(&[Operation::Create, Operation::Update])],
        failure_policy: Known::Value(fp),
        side_effects: Some(Known::Value(SideEffects::None)),
        match_policy: Known::Value(MatchPolicy::Equivalent),
        reinvocation: mutating.then_some(Known::Value(ReinvocationPolicy::IfNeeded)),
        namespace_selector: SelectorView {
            match_labels: BTreeMap::default(),
            match_expressions: vec![SelectorRequirement {
                key: "kubernetes.io/metadata.name".to_owned(),
                op: Known::Value(SelectorOp::NotIn),
                values: vec!["kube-system".to_owned()],
            }],
        },
        object_selector: SelectorView::default(),
        timeout_seconds: 5,
        review_versions: vec!["v1".to_owned()],
        match_conditions: Vec::new(),
    }
}

fn config(kind: AdmissionKind, name: &str, hook: WebhookView) -> AdmissionDetail {
    let fail = u32::from(hook.failure_policy == Known::Value(FailurePolicy::Fail));
    AdmissionDetail {
        row: AdmissionRow {
            kind,
            name: name.to_owned(),
            created: Some(created(90)),
            facts: AdmissionFacts::Webhooks {
                webhooks: 1,
                fail_closed: fail,
            },
        },
        body: AdmissionBody::Webhooks(vec![hook]),
    }
}

fn webhook_configs() -> Vec<AdmissionDetail> {
    let images = config(
        AdmissionKind::ValidatingWebhook,
        "images.policy.example.com",
        webhook(
            "images.policy.example.com",
            ClientTarget::Service {
                namespace: "policy".to_owned(),
                name: "image-policy".to_owned(),
                path: Some("/validate".to_owned()),
                port: 443,
            },
            FailurePolicy::Fail,
            false,
        ),
    );
    let sidecar = config(
        AdmissionKind::MutatingWebhook,
        "sidecar.example.com",
        webhook(
            "sidecar.example.com",
            ClientTarget::Url("https://inject.example.com/mutate".to_owned()),
            FailurePolicy::Ignore,
            true,
        ),
    );
    vec![images, sidecar]
}

fn validating_policy() -> AdmissionDetail {
    AdmissionDetail {
        row: AdmissionRow {
            kind: AdmissionKind::ValidatingPolicy,
            name: "require-owner-label".to_owned(),
            created: Some(created(40)),
            facts: AdmissionFacts::Policy {
                expressions: 1,
                parameterised: false,
            },
        },
        body: AdmissionBody::ValidatingPolicy {
            param_kind: None,
            constraints: MatchView {
                resource_rules: vec![AdmissionRule {
                    operations: vec![
                        Known::Value(Operation::Create),
                        Known::Value(Operation::Update),
                    ],
                    api_groups: vec!["apps".to_owned()],
                    api_versions: vec!["v1".to_owned()],
                    resources: vec!["deployments".to_owned()],
                    scope: Known::Value(RuleScope::All),
                }],
                ..MatchView::default()
            },
            failure_policy: Known::Value(FailurePolicy::Fail),
            validations: vec![ValidationView {
                expression: "has(object.metadata.labels) && 'owner' in object.metadata.labels"
                    .to_owned(),
                message: Some("every Deployment needs an owner label".to_owned()),
                message_expression: None,
                reason: Some("Invalid".to_owned()),
            }],
            match_conditions: vec![NamedExpression {
                name: "not-system".to_owned(),
                expression: "!object.metadata.namespace.startsWith('kube-')".to_owned(),
            }],
            variables: Vec::new(),
        },
    }
}

fn binding_object() -> AdmissionDetail {
    AdmissionDetail {
        row: AdmissionRow {
            kind: AdmissionKind::ValidatingPolicyBinding,
            name: "require-owner-label-payments".to_owned(),
            created: Some(created(40)),
            facts: AdmissionFacts::Binding {
                policy: "require-owner-label".to_owned(),
            },
        },
        body: AdmissionBody::ValidatingBinding {
            policy: "require-owner-label".to_owned(),
            param_ref: None,
            match_resources: MatchView {
                namespace_selector: SelectorView {
                    match_labels: [(
                        "kubernetes.io/metadata.name".to_owned(),
                        "payments".to_owned(),
                    )]
                    .into(),
                    match_expressions: Vec::new(),
                },
                ..MatchView::default()
            },
            actions: vec![
                Known::Value(ValidationAction::Deny),
                Known::Value(ValidationAction::Audit),
            ],
        },
    }
}

fn admission_objects() -> Vec<AdmissionDetail> {
    let mut all = webhook_configs();
    all.push(validating_policy());
    all.push(binding_object());
    all
}

fn admission_states() -> Vec<AdmissionKindState> {
    AdmissionKind::ALL
        .into_iter()
        .map(|kind| AdmissionKindState {
            kind,
            served: match kind {
                AdmissionKind::MutatingPolicy | AdmissionKind::MutatingPolicyBinding => {
                    kind.served(&[])
                }
                AdmissionKind::ValidatingWebhook
                | AdmissionKind::MutatingWebhook
                | AdmissionKind::ValidatingPolicy
                | AdmissionKind::ValidatingPolicyBinding => kind.served(&["v1".to_owned()]),
            },
        })
        .collect()
}

/// `staging-eu`: Gateway API installed (no `TLSRoute` or `TCPRoute`), webhooks and policies, no
/// `MutatingAdmissionPolicy` (as on kind 1.30).
pub(crate) fn staging() -> NetScenario {
    NetScenario {
        gateway_kinds: Some(gateway_states()),
        gateway: gateway_objects(),
        admission_kinds: Some(admission_states()),
        admission: admission_objects(),
    }
}

/// A cluster with no Gateway API and only the built-in admission kinds, no objects.
pub(crate) fn bare() -> NetScenario {
    NetScenario {
        gateway_kinds: Some(
            GatewayKind::ALL
                .into_iter()
                .map(|kind| GatewayKindState {
                    kind,
                    served: kind.served(&[]),
                })
                .collect(),
        ),
        gateway: Vec::new(),
        admission_kinds: Some(admission_states()),
        admission: Vec::new(),
    }
}
