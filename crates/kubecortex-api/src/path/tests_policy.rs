//! The `NetworkPolicy` prediction. Provenance: `derived` K2 (`docs/plans/wave-38.md`, the Kubernetes
//! `NetworkPolicy` concepts page): isolated when a policy with Ingress selects the pod; policies add;
//! an empty `podSelector` selects all; `podSelector` alone in a peer is the policy's namespace;
//! `namespaceSelector` alone is every pod of matching namespaces; a rule with no `ports` allows all
//! ports. Whether the network plugin enforces is `pending` (a prediction, said so on the hop).

use super::tests::{inputs, labels};
use super::*;
use kubecortex_core::{HopState, PathVerdict};

fn deny_all() -> PolicyFacts {
    PolicyFacts {
        name: "payments-default-deny".to_owned(),
        selector: Selector::default(),
        ingress: true,
        rules: Vec::new(),
    }
}

fn allow_checkout(port: PolicyPort) -> PolicyFacts {
    PolicyFacts {
        name: "allow-checkout".to_owned(),
        selector: Selector::labels(&[("app", "gateway")]),
        ingress: true,
        rules: vec![PolicyRule {
            ports: vec![port],
            from: vec![Peer::Namespaces(
                Selector::labels(&[("kubernetes.io/metadata.name", "checkout")]),
                Some(Selector::labels(&[("app", "checkout-api")])),
            )],
        }],
    }
}

fn tcp(port: i32) -> PolicyPort {
    PolicyPort {
        port: Some(PortRef::Number(port)),
        end_port: None,
        protocol: "TCP".to_owned(),
    }
}

fn from_checkout() -> Sender {
    Sender::Pods(SenderPods {
        label: "pods app=checkout-api in checkout".to_owned(),
        namespace: "checkout".to_owned(),
        namespace_labels: Some(labels(&[("kubernetes.io/metadata.name", "checkout")])),
        pods: vec![labels(&[("app", "checkout-api")])],
    })
}

fn policy_hop_of(i: &PathInputs) -> kubecortex_core::PathHop {
    work_out(i).hops.last().cloned().expect("a policy hop")
}

#[test]
fn no_policy_selecting_the_pods_passes_with_nothing_filtered() {
    let h = policy_hop_of(&inputs(&[true, true]));
    assert_eq!(h.state, HopState::Passes);
    assert_eq!(
        h.text,
        "No policy selects these pods, so nothing is filtered"
    );
    assert!(
        h.note
            .is_some_and(|n| n.contains("network plugin enforces"))
    );
}

#[test]
fn a_rule_that_names_the_sender_and_the_pod_port_allows_it() {
    // derived K2: default-deny isolates the pods; allow-checkout allows namespace checkout, pods
    // app=checkout-api, TCP 8080. The Service's targetPort http resolves to 8080: allowed.
    let mut i = inputs(&[true, true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(8080))]);
    i.sender = from_checkout();
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Passes);
    assert!(
        h.text
            .ends_with("Allowed for pods app=checkout-api in checkout")
    );
}

#[test]
fn the_pod_port_is_matched_not_the_service_port() {
    // derived K2: the rule says 80 (the Service port); the pod listens on 8080, so it is denied.
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(80))]);
    i.sender = from_checkout();
    assert_eq!(policy_hop_of(&i).state, HopState::Broken);
}

#[test]
fn another_sender_is_dropped_when_no_rule_names_it() {
    let mut i = inputs(&[true, true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(8080))]);
    i.sender = Sender::Pods(SenderPods {
        label: "pods app=edge-proxy in ingress".to_owned(),
        namespace: "ingress".to_owned(),
        namespace_labels: Some(labels(&[("kubernetes.io/metadata.name", "ingress")])),
        pods: vec![labels(&[("app", "edge-proxy")])],
    });
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Broken);
    assert!(
        h.text
            .contains("No rule allows pods app=edge-proxy in ingress")
    );
    // derived: hops are From (0), Service (1), Ready pods (2), Network policy (3).
    assert_eq!(work_out(&i).verdict(), PathVerdict::BrokenAt(3));
}

#[test]
fn isolated_pods_with_no_chosen_sender_are_unknown_and_list_the_rules() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(8080))]);
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Unknown);
    assert!(
        h.text
            .contains("allow-checkout, payments-default-deny select these pods")
    );
    assert!(h.text.contains("allows nothing in"));
}

#[test]
fn an_unreadable_sender_namespace_is_unknown_never_denied() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(8080))]);
    let Sender::Pods(mut s) = from_checkout() else {
        panic!("a pod sender");
    };
    s.namespace_labels = None;
    i.sender = Sender::Pods(s);
    assert_eq!(policy_hop_of(&i).state, HopState::Unknown);
}

#[test]
fn an_unknown_sender_is_unknown_with_its_reason() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![deny_all()]);
    i.sender = Sender::Unknown("which pods carry Gateway traffic is not known".to_owned());
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Unknown);
    assert!(
        h.text
            .contains("which pods carry Gateway traffic is not known")
    );
}

#[test]
fn a_policy_kind_the_app_does_not_read_makes_the_hop_unknown_and_names_it() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![deny_all(), allow_checkout(tcp(8080))]);
    i.sender = from_checkout();
    i.other_policy_kinds = Read::Value(vec![OtherPolicyKind {
        kind: "CiliumNetworkPolicy".to_owned(),
        group: "cilium.io".to_owned(),
    }]);
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Unknown);
    assert!(h.text.contains("CiliumNetworkPolicy (cilium.io)"));
    assert!(h.text.contains("The NetworkPolicies alone: "));
    assert!(h.text.contains("Allowed for pods app=checkout-api"));
}

#[test]
fn unread_policies_are_unknown_not_allowed() {
    let mut i = inputs(&[true]);
    i.policies = Read::Unread("forbidden".to_owned());
    assert_eq!(policy_hop_of(&i).state, HopState::Unknown);
    let mut j = inputs(&[true]);
    j.other_policy_kinds = Read::Unread("discovery failed".to_owned());
    assert_eq!(policy_hop_of(&j).state, HopState::Unknown);
}

#[test]
fn a_policy_that_selects_only_some_of_the_pods_gives_a_degraded_hop() {
    // derived K2: gateway-0 carries tier=a and is isolated by the deny policy (no rules); gateway-1
    // carries no tier, so no policy selects it and it accepts everything. 1 of 2 pods accept.
    let mut i = inputs(&[true, true]);
    if let Read::Value(p) = &mut i.pods {
        p[0].labels.insert("tier".to_owned(), "a".to_owned());
    }
    i.policies = Read::Value(vec![PolicyFacts {
        name: "tier-a-deny".to_owned(),
        selector: Selector::labels(&[("tier", "a")]),
        ingress: true,
        rules: Vec::new(),
    }]);
    i.sender = from_checkout();
    let h = policy_hop_of(&i);
    assert_eq!(h.state, HopState::Degraded);
    assert!(h.text.contains("allowed to 1 of 2 pods"));
}

#[test]
fn an_egress_only_policy_does_not_isolate_ingress() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![PolicyFacts {
        ingress: false,
        ..deny_all()
    }]);
    assert_eq!(policy_hop_of(&i).state, HopState::Passes);
}

#[test]
fn a_pod_selector_peer_means_the_policys_own_namespace() {
    // derived K2: the policy is in payments; a peer with only podSelector app=batch.
    let policy = PolicyFacts {
        name: "same-ns".to_owned(),
        selector: Selector::default(),
        ingress: true,
        rules: vec![PolicyRule {
            ports: Vec::new(),
            from: vec![Peer::Pods(Selector::labels(&[("app", "batch")]))],
        }],
    };
    let sender = |ns: &str| {
        Sender::Pods(SenderPods {
            label: format!("pods app=batch in {ns}"),
            namespace: ns.to_owned(),
            namespace_labels: Some(labels(&[])),
            pods: vec![labels(&[("app", "batch")])],
        })
    };
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![policy]);
    i.sender = sender("payments");
    assert_eq!(policy_hop_of(&i).state, HopState::Passes);
    i.sender = sender("other");
    assert_eq!(policy_hop_of(&i).state, HopState::Broken);
}

#[test]
fn an_ip_block_peer_cannot_place_a_pod_so_it_is_unknown() {
    let mut i = inputs(&[true]);
    i.policies = Read::Value(vec![PolicyFacts {
        name: "cidr".to_owned(),
        selector: Selector::default(),
        ingress: true,
        rules: vec![PolicyRule {
            ports: Vec::new(),
            from: vec![Peer::IpBlock("10.0.0.0/8".to_owned())],
        }],
    }]);
    i.sender = from_checkout();
    assert_eq!(policy_hop_of(&i).state, HopState::Unknown);
}

#[test]
fn a_port_range_and_a_named_policy_port_are_matched_against_the_pod_port() {
    // derived K2: endPort makes 8000..=8100 contain 8080; a named port resolves against the pod's
    // container ports (http is 8080 on the test pods); a protocol mismatch denies.
    let with = |port: PolicyPort| {
        let mut i = inputs(&[true]);
        i.policies = Read::Value(vec![deny_all(), allow_checkout(port)]);
        i.sender = from_checkout();
        policy_hop_of(&i).state
    };
    let range = PolicyPort {
        port: Some(PortRef::Number(8000)),
        end_port: Some(8100),
        protocol: "TCP".to_owned(),
    };
    assert_eq!(with(range), HopState::Passes);
    let named = PolicyPort {
        port: Some(PortRef::Name("http".to_owned())),
        end_port: None,
        protocol: "TCP".to_owned(),
    };
    assert_eq!(with(named), HopState::Passes);
    let udp = PolicyPort {
        protocol: "UDP".to_owned(),
        ..tcp(8080)
    };
    assert_eq!(with(udp), HopState::Broken);
}

#[test]
fn senders_are_offered_only_where_a_policy_names_a_pod_group_by_labels() {
    let policies = vec![deny_all(), allow_checkout(tcp(8080))];
    let sources = peer_sources(&policies, "payments");
    assert_eq!(sources.len(), 1);
    assert_eq!(
        sources.first().map(|s| s.label.as_str()),
        Some("From pods app=checkout-api in checkout")
    );
    let key = sources.first().map_or_else(String::new, |s| s.key.clone());
    assert_eq!(
        resolve_peer_key(&key),
        Some(("checkout".to_owned(), labels(&[("app", "checkout-api")])))
    );
    assert_eq!(resolve_peer_key("ingress|x"), None);
}

#[test]
fn selectors_follow_the_api_rules() {
    // derived K1: matchExpressions In, NotIn, Exists, DoesNotExist; an empty selector matches all.
    let l = labels(&[("app", "a"), ("tier", "x")]);
    let expr = |op, values: &[&str]| Selector {
        match_labels: Labels::new(),
        expressions: vec![Expr {
            key: "tier".to_owned(),
            op,
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        }],
    };
    assert!(Selector::default().matches(&l));
    assert!(expr(Op::In, &["x", "y"]).matches(&l));
    assert!(!expr(Op::In, &["y"]).matches(&l));
    assert!(expr(Op::NotIn, &["y"]).matches(&l));
    assert!(expr(Op::NotIn, &["x"]).matches(&labels(&[])));
    assert!(expr(Op::Exists, &[]).matches(&l));
    assert!(expr(Op::DoesNotExist, &[]).matches(&labels(&[("app", "a")])));
    assert!(!Selector::labels(&[("app", "b")]).matches(&l));
}
