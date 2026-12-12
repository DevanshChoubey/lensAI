//! Provenance: `derived`, from the RBAC reference (read 2026-12-12,
//! <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>): a `RoleBinding` grants inside
//! its namespace even for a `ClusterRole`; a `ClusterRoleBinding` grants everywhere; a
//! `ClusterRoleBinding` cannot name a Role; permissions only add. Names are fictional.

use super::*;
use crate::LabelSelector;
use std::collections::BTreeMap;

pub(super) fn rule(groups: &[&str], res: &[&str], verbs: &[&str]) -> PolicyRule {
    let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect();
    PolicyRule {
        api_groups: own(groups),
        resources: own(res),
        verbs: own(verbs),
        ..PolicyRule::default()
    }
}

pub(super) fn cluster_role(name: &str, rules: Vec<PolicyRule>) -> RoleDef {
    RoleDef {
        kind: RoleKind::ClusterRole,
        name: name.to_owned(),
        namespace: None,
        labels: BTreeMap::new(),
        rules,
        aggregation: None,
    }
}

pub(super) fn sa(ns: &str, name: &str) -> Subject {
    Subject {
        kind: SubjectKind::ServiceAccount,
        name: name.to_owned(),
        namespace: Some(ns.to_owned()),
    }
}

pub(super) fn binding(
    kind: BindingKind,
    name: &str,
    ns: Option<&str>,
    role: (RoleKind, &str),
    who: &Subject,
) -> RbacBinding {
    RbacBinding {
        kind,
        name: name.to_owned(),
        namespace: ns.map(str::to_owned),
        role: RoleRef {
            kind: role.0,
            name: role.1.to_owned(),
        },
        subjects: vec![who.clone()],
    }
}

#[test]
fn a_rolebinding_to_a_clusterrole_grants_only_in_its_namespace_and_rules_merge() {
    // derived: bot is bound to ClusterRole "reader" (get pods) by a RoleBinding in "payments"
    // and by one in "ingress", and to ClusterRole "writer" (create pods, get pods) by a
    // RoleBinding in "payments". Per the RBAC reference the grants are per namespace and add:
    // payments pods = get + create (from both bindings), ingress pods = get; nothing cluster-wide.
    let bot = sa("kube-system", "bot");
    let rb = BindingKind::RoleBinding;
    let objects = RbacObjects {
        bindings: vec![
            binding(
                rb,
                "r-pay",
                Some("payments"),
                (RoleKind::ClusterRole, "reader"),
                &bot,
            ),
            binding(
                rb,
                "r-ing",
                Some("ingress"),
                (RoleKind::ClusterRole, "reader"),
                &bot,
            ),
            binding(
                rb,
                "w-pay",
                Some("payments"),
                (RoleKind::ClusterRole, "writer"),
                &bot,
            ),
        ],
        roles: vec![
            cluster_role("reader", vec![rule(&[""], &["pods"], &["get"])]),
            cluster_role("writer", vec![rule(&[""], &["pods"], &["create", "get"])]),
        ],
        ..RbacObjects::default()
    };
    let e = effective(&bot, &objects);
    let got: Vec<(String, Vec<String>, Vec<String>)> = e
        .rules
        .iter()
        .map(|r| (r.scope.words(), r.verbs.clone(), r.via.clone()))
        .collect();
    let own = |v: &[&str]| -> Vec<String> { v.iter().map(|s| (*s).to_owned()).collect() };
    assert_eq!(
        got,
        vec![
            (
                "namespace ingress".to_owned(),
                own(&["get"]),
                own(&["r-ing"])
            ),
            (
                "namespace payments".to_owned(),
                own(&["get", "create"]),
                own(&["r-pay", "w-pay"])
            ),
        ]
    );
    assert_eq!(e.unresolved.len(), 0);
}

#[test]
fn only_bindings_that_name_the_subject_count_and_a_serviceaccount_needs_its_namespace() {
    // derived: a ServiceAccount subject is named by namespace and name (RBAC reference,
    // "Referring to subjects"); the same name in another namespace is another account.
    let (bot, other) = (sa("kube-system", "bot"), sa("payments", "bot"));
    let cb = BindingKind::ClusterRoleBinding;
    let objects = RbacObjects {
        bindings: vec![binding(cb, "b", None, (RoleKind::ClusterRole, "r"), &other)],
        roles: vec![cluster_role("r", vec![rule(&[""], &["pods"], &["get"])])],
        ..RbacObjects::default()
    };
    assert_eq!(effective(&bot, &objects).bindings.len(), 0);
    assert_eq!(effective(&other, &objects).rules.len(), 1);
}

#[test]
fn a_role_that_is_missing_says_why_and_never_reads_as_no_rules() {
    // derived: A1. A binding whose role list was not readable gives NotRead; one whose list was
    // read and lacks the role gives DoesNotExist; a ClusterRoleBinding naming a Role is invalid
    // (RBAC reference) and grants nothing.
    let bot = sa("kube-system", "bot");
    let (rb, cb) = (BindingKind::RoleBinding, BindingKind::ClusterRoleBinding);
    let mut objects = RbacObjects {
        bindings: vec![
            binding(rb, "a", Some("x"), (RoleKind::ClusterRole, "gone"), &bot),
            binding(cb, "b", None, (RoleKind::Role, "local"), &bot),
        ],
        roles: vec![RoleDef {
            kind: RoleKind::Role,
            namespace: Some("x".to_owned()),
            ..cluster_role("local", vec![rule(&[""], &["pods"], &["get"])])
        }],
        ..RbacObjects::default()
    };
    let e = effective(&bot, &objects);
    assert_eq!(e.rules.len(), 0);
    assert_eq!(
        e.unresolved.iter().map(|u| u.why).collect::<Vec<_>>(),
        vec![UnresolvedWhy::DoesNotExist, UnresolvedWhy::DoesNotExist]
    );
    objects.unread = vec![RbacKind::ClusterRoles];
    let e = effective(&bot, &objects);
    assert_eq!(
        e.unresolved.first().map(|u| u.why),
        Some(UnresolvedWhy::NotRead)
    );
}

#[test]
fn a_role_is_found_in_the_namespace_of_its_rolebinding_only() {
    // derived: a RoleBinding may name a Role in its own namespace only (RBAC reference).
    let bot = sa("kube-system", "bot");
    let objects = RbacObjects {
        bindings: vec![binding(
            BindingKind::RoleBinding,
            "b",
            Some("a"),
            (RoleKind::Role, "r"),
            &bot,
        )],
        roles: vec![RoleDef {
            kind: RoleKind::Role,
            namespace: Some("b".to_owned()),
            ..cluster_role("r", vec![rule(&[""], &["pods"], &["get"])])
        }],
        ..RbacObjects::default()
    };
    let e = effective(&bot, &objects);
    assert_eq!(e.rules.len(), 0);
    assert_eq!(e.unresolved.len(), 1);
}

#[test]
fn verbs_come_in_a_fixed_order_with_unknown_ones_after_and_the_wildcard_last() {
    // derived: the table lists get, list, watch, create, update, patch, delete first (the usual
    // reading order); anything else (deletecollection, escalate) follows alphabetically; `*` last.
    let bot = sa("n", "bot");
    let objects = RbacObjects {
        bindings: vec![binding(
            BindingKind::ClusterRoleBinding,
            "b",
            None,
            (RoleKind::ClusterRole, "r"),
            &bot,
        )],
        roles: vec![cluster_role(
            "r",
            vec![rule(
                &[""],
                &["pods"],
                &["*", "escalate", "delete", "deletecollection", "get", "bind"],
            )],
        )],
        ..RbacObjects::default()
    };
    let e = effective(&bot, &objects);
    assert_eq!(
        e.rules.first().map(|r| r.verbs.join(",")),
        Some("get,delete,bind,deletecollection,escalate,*".to_owned())
    );
}

#[test]
fn a_rule_with_names_stays_a_row_of_its_own() {
    // derived: resourceNames limit a rule to the named objects (RBAC reference), so a rule for
    // named ConfigMaps is not merged into one for every ConfigMap.
    let bot = sa("n", "bot");
    let mut named = rule(&[""], &["configmaps"], &["get"]);
    named.resource_names = vec!["flags".to_owned()];
    let objects = RbacObjects {
        bindings: vec![binding(
            BindingKind::RoleBinding,
            "b",
            Some("n"),
            (RoleKind::ClusterRole, "r"),
            &bot,
        )],
        roles: vec![cluster_role(
            "r",
            vec![named, rule(&[""], &["configmaps"], &["list"])],
        )],
        ..RbacObjects::default()
    };
    let e = effective(&bot, &objects);
    assert_eq!(e.rules.len(), 2);
    assert_eq!(e.rules.iter().filter(|r| r.names == ["flags"]).count(), 1);
}

#[test]
fn an_aggregated_role_lists_the_clusterroles_its_selectors_match() {
    // derived: RBAC reference, "Aggregated ClusterRoles": the controller combines the rules of
    // every ClusterRole whose labels match a clusterRoleSelector. "agg" selects
    // team/aggregate-to-agg=true; "a" and "c" carry it, "b" carries it as "false", the role
    // itself is not its own source.
    let label = |v: &str| BTreeMap::from([("team/aggregate-to-agg".to_owned(), v.to_owned())]);
    let selector = LabelSelector {
        labels: label("true"),
        expressions: Vec::new(),
    };
    let mut agg = cluster_role("agg", Vec::new());
    agg.aggregation = Some(vec![selector]);
    agg.labels = label("true");
    let mut a = cluster_role("a", Vec::new());
    a.labels = label("true");
    let mut b = cluster_role("b", Vec::new());
    b.labels = label("false");
    let mut c = cluster_role("c", Vec::new());
    c.labels = label("true");
    let objects = RbacObjects {
        roles: vec![agg.clone(), a, b, c],
        ..RbacObjects::default()
    };
    let from = aggregated_from(&agg, &objects);
    assert_eq!(
        from.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        vec!["a", "c"]
    );
    assert_eq!(
        from[0].labels,
        vec!["team/aggregate-to-agg=true".to_owned()]
    );
    // A role with no aggregationRule is not aggregated.
    assert_eq!(aggregated_from(&objects.roles[1], &objects).len(), 0);
}

#[test]
fn a_review_is_scoped_to_the_namespace_asked_and_has_no_source() {
    // derived: SelfSubjectRulesReview (authorization.k8s.io/v1) answers for `spec.namespace`
    // with verbs, apiGroups, resources and resourceNames per rule and no binding or scope, so
    // every merged rule is in that namespace and has no `via`.
    let review = RulesReview {
        namespace: "checkout".to_owned(),
        resource_rules: vec![
            ResourceRule {
                verbs: vec!["list".to_owned(), "get".to_owned()],
                api_groups: vec![String::new()],
                resources: vec!["pods".to_owned()],
                resource_names: Vec::new(),
            },
            ResourceRule {
                verbs: vec!["watch".to_owned()],
                api_groups: vec![String::new()],
                resources: vec!["pods".to_owned()],
                resource_names: Vec::new(),
            },
        ],
        non_resource_rules: vec![NonResourceRule {
            verbs: vec!["get".to_owned()],
            urls: vec!["/healthz".to_owned()],
        }],
        ..RulesReview::default()
    };
    let (rules, urls) = merge_review(&review);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].verbs, vec!["get", "list", "watch"]);
    assert_eq!(rules[0].scope.words(), "namespace checkout");
    assert_eq!(rules[0].via.len(), 0);
    assert_eq!(urls.len(), 1);
    assert_eq!(urls[0].url, "/healthz");
}

#[test]
fn subjects_are_the_serviceaccounts_that_exist_and_everyone_a_binding_names() {
    // derived: a ServiceAccount with no binding can still be asked about; users and groups exist
    // only as binding subjects (they are not API objects).
    let (a, b) = (sa("n", "a"), sa("n", "b"));
    let group = Subject {
        kind: SubjectKind::Group,
        name: "ops".to_owned(),
        namespace: None,
    };
    let objects = RbacObjects {
        bindings: vec![RbacBinding {
            subjects: vec![a.clone(), group.clone()],
            ..binding(
                BindingKind::ClusterRoleBinding,
                "x",
                None,
                (RoleKind::ClusterRole, "r"),
                &a,
            )
        }],
        service_accounts: vec![ServiceAccountRef {
            namespace: "n".to_owned(),
            name: "b".to_owned(),
        }],
        ..RbacObjects::default()
    };
    assert_eq!(objects.subjects(), vec![a, b, group]);
}
