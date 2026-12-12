//! The demo's RBAC objects (Wave 40, Permissions), after the mock's `W40_SUBJ`, `W40_BIND` and
//! `W40_ROLE`. Fictional. The three `ServiceAccounts` and the bindings named in the Service
//! accounts and Roles and bindings demo lists are the same objects.

use kubecortex_core::{
    BindingKind, Identity, LabelSelector, NonResourceRule, PolicyRule, RbacBinding, RbacObjects,
    ResourceRule, RoleDef, RoleKind, RoleRef, RulesReview, ServiceAccountRef, Subject, SubjectKind,
    effective,
};
use std::collections::BTreeMap;

const RO: &[&str] = &["get", "list", "watch"];
const WRITE: &[&str] = &["create", "update", "patch", "delete"];

fn own(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn rule(group: &str, resources: &[&str], verbs: &[&str]) -> PolicyRule {
    PolicyRule {
        api_groups: own(&[group]),
        resources: own(resources),
        verbs: own(verbs),
        ..PolicyRule::default()
    }
}

fn named(mut r: PolicyRule, names: &[&str]) -> PolicyRule {
    r.resource_names = own(names);
    r
}

/// What the built-in `view` aggregates: the mock's `W40_VIEW`.
fn view_rules() -> Vec<PolicyRule> {
    vec![
        rule(
            "",
            &[
                "pods",
                "pods/log",
                "services",
                "endpoints",
                "configmaps",
                "namespaces",
                "persistentvolumeclaims",
                "events",
            ],
            RO,
        ),
        rule(
            "apps",
            &["deployments", "statefulsets", "daemonsets", "replicasets"],
            RO,
        ),
        rule("batch", &["jobs", "cronjobs"], RO),
        rule("networking.k8s.io", &["ingresses"], RO),
        rule("ledger.example.com", &["syncs"], RO),
        rule("metrics.k8s.io", &["pods"], RO),
    ]
}

fn labelled(mut role: RoleDef, labels: &[&str]) -> RoleDef {
    for l in labels {
        role.labels
            .insert(format!("rbac.authorization.k8s.io/{l}"), "true".to_owned());
    }
    role
}

fn cluster_role(name: &str, rules: Vec<PolicyRule>) -> RoleDef {
    RoleDef {
        kind: RoleKind::ClusterRole,
        name: name.to_owned(),
        namespace: None,
        labels: BTreeMap::new(),
        rules,
        aggregation: None,
    }
}

fn aggregating(name: &str, label: &str, rules: Vec<PolicyRule>) -> RoleDef {
    let mut role = cluster_role(name, rules);
    role.aggregation = Some(vec![LabelSelector {
        labels: BTreeMap::from([(
            format!("rbac.authorization.k8s.io/{label}"),
            "true".to_owned(),
        )]),
        expressions: Vec::new(),
    }]);
    role
}

fn role(ns: &str, name: &str, rules: Vec<PolicyRule>) -> RoleDef {
    RoleDef {
        namespace: Some(ns.to_owned()),
        kind: RoleKind::Role,
        ..cluster_role(name, rules)
    }
}

fn roles() -> Vec<RoleDef> {
    let mut edit = view_rules();
    edit.push(rule("", &["secrets"], &[RO, WRITE].concat()));
    edit.push(rule("", &["pods/exec", "pods/portforward"], &["create"]));
    edit.push(rule("apps", &["deployments"], WRITE));
    edit.push(rule("batch", &["jobs"], WRITE));
    let mut out = vec![
        cluster_role(
            "cluster-admin",
            vec![
                rule("*", &["*"], &["*"]),
                // The built-in role also grants every non-resource URL.
                PolicyRule {
                    non_resource_urls: own(&["*"]),
                    verbs: own(&["*"]),
                    ..PolicyRule::default()
                },
            ],
        ),
        aggregating("view", "aggregate-to-view", view_rules()),
        aggregating("edit", "aggregate-to-edit", edit),
        labelled(
            cluster_role("system:aggregate-to-view", Vec::new()),
            &["aggregate-to-view"],
        ),
        labelled(
            cluster_role("system:aggregate-to-edit", Vec::new()),
            &["aggregate-to-edit"],
        ),
        labelled(
            cluster_role("ledger-crds-view", Vec::new()),
            &["aggregate-to-view"],
        ),
        labelled(
            cluster_role("ledger-crds-edit", Vec::new()),
            &["aggregate-to-edit"],
        ),
        labelled(
            cluster_role("metrics-view", Vec::new()),
            &["aggregate-to-view"],
        ),
        cluster_role(
            "security-audit",
            vec![
                rule("", &["secrets", "pods"], RO),
                rule("", &["users", "groups"], &["impersonate"]),
                rule("", &["nodes/proxy"], &["get"]),
            ],
        ),
        role(
            "payments",
            "gateway-config-reader",
            vec![named(rule("", &["configmaps"], RO), &["gateway-config"])],
        ),
        role(
            "checkout",
            "flags-reader",
            vec![named(rule("", &["configmaps"], RO), &["checkout-flags"])],
        ),
        role(
            "kube-system",
            "leader-election",
            vec![
                rule(
                    "coordination.k8s.io",
                    &["leases"],
                    &["get", "list", "watch", "create", "update"],
                ),
                rule("", &["events"], &["create", "patch"]),
            ],
        ),
    ];
    // `view` is also one of the roles `edit` aggregates (it carries aggregate-to-edit).
    if let Some(view) = out.iter_mut().find(|r| r.name == "view") {
        view.labels.insert(
            "rbac.authorization.k8s.io/aggregate-to-edit".to_owned(),
            "true".to_owned(),
        );
    }
    out
}

/// A `ServiceAccount` subject.
#[must_use]
fn service_account(namespace: &str, name: &str) -> Subject {
    Subject {
        kind: SubjectKind::ServiceAccount,
        name: name.to_owned(),
        namespace: Some(namespace.to_owned()),
    }
}

fn subject(kind: SubjectKind, name: &str) -> Subject {
    Subject {
        kind,
        name: name.to_owned(),
        namespace: None,
    }
}

fn bind(
    kind: BindingKind,
    (name, ns): (&str, Option<&str>),
    role: (RoleKind, &str),
    who: Subject,
) -> RbacBinding {
    RbacBinding {
        kind,
        name: name.to_owned(),
        namespace: ns.map(str::to_owned),
        role: RoleRef {
            kind: role.0,
            name: role.1.to_owned(),
        },
        subjects: vec![who],
    }
}

fn bindings() -> Vec<RbacBinding> {
    use BindingKind::{ClusterRoleBinding as Crb, RoleBinding as Rb};
    use RoleKind::{ClusterRole as Cr, Role};
    let group = |n| subject(SubjectKind::Group, n);
    let mut out = vec![
        bind(
            Rb,
            ("payments-gateway-config", Some("payments")),
            (Role, "gateway-config-reader"),
            service_account("payments", "payments-gateway"),
        ),
        bind(
            Rb,
            ("payments-gateway-view", Some("payments")),
            (Cr, "view"),
            service_account("payments", "payments-gateway"),
        ),
        bind(
            Rb,
            ("checkout-api-flags", Some("checkout")),
            (Role, "flags-reader"),
            service_account("checkout", "checkout-api"),
        ),
        bind(
            Crb,
            ("deploy-bot-admin", None),
            (Cr, "cluster-admin"),
            service_account("kube-system", "deploy-bot"),
        ),
        bind(
            Rb,
            ("deploy-bot-ingress", Some("ingress")),
            (Cr, "edit"),
            service_account("kube-system", "deploy-bot"),
        ),
        bind(
            Rb,
            ("deploy-bot-leases", Some("kube-system")),
            (Role, "leader-election"),
            service_account("kube-system", "deploy-bot"),
        ),
        bind(
            Rb,
            ("payments-readers", Some("payments")),
            (Cr, "view"),
            group("payments-oncall"),
        ),
        bind(
            Rb,
            ("checkout-edit", Some("checkout")),
            (Cr, "edit"),
            group("checkout-devs"),
        ),
        bind(
            Crb,
            ("security-audit", None),
            (Cr, "security-audit"),
            group("security-audit"),
        ),
        bind(
            Crb,
            ("dev-readonly", None),
            (Cr, "view"),
            subject(SubjectKind::User, "dev@example.com"),
        ),
    ];
    out.sort_by(|a, b| (a.kind, &a.namespace, &a.name).cmp(&(b.kind, &b.namespace, &b.name)));
    out
}

/// The demo's RBAC objects.
#[must_use]
pub(super) fn objects() -> RbacObjects {
    let mut roles = roles();
    roles.sort_by(|a, b| (a.kind, &a.namespace, &a.name).cmp(&(b.kind, &b.namespace, &b.name)));
    RbacObjects {
        bindings: bindings(),
        roles,
        service_accounts: [
            ("checkout", "checkout-api"),
            ("kube-system", "deploy-bot"),
            ("payments", "payments-gateway"),
        ]
        .into_iter()
        .map(|(namespace, name)| ServiceAccountRef {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        })
        .collect(),
        unread: Vec::new(),
    }
}

/// Who the demo's current user is: the mock's `dev@example.com` in `payments-oncall`.
#[must_use]
pub(super) fn identity() -> Identity {
    Identity {
        username: "dev@example.com".to_owned(),
        groups: own(&["payments-oncall", "system:authenticated"]),
    }
}

/// The demo's `SelfSubjectRulesReview` for `namespace`: what the user and group of
/// [`identity`] are granted there by the demo's bindings (a cluster-wide binding or one in that
/// namespace), as the server lists it, with no source. `incomplete` marks the mock's incomplete
/// state.
#[must_use]
pub(super) fn review(namespace: &str, incomplete: bool) -> RulesReview {
    let objects = objects();
    let who = [
        subject(SubjectKind::User, "dev@example.com"),
        subject(SubjectKind::Group, "payments-oncall"),
    ];
    let mut resource_rules = Vec::new();
    for subject in &who {
        let e = effective(subject, &objects);
        for b in &e.bindings {
            if b.namespace.as_deref().is_some_and(|n| n != namespace) {
                continue;
            }
            let found = kubecortex_core::find_role(&objects, &b.role, b.namespace.as_deref());
            for r in found.iter().flat_map(|r| &r.rules) {
                resource_rules.push(ResourceRule {
                    verbs: r.verbs.clone(),
                    api_groups: r.api_groups.clone(),
                    resources: r.resources.clone(),
                    resource_names: r.resource_names.clone(),
                });
            }
        }
    }
    RulesReview {
        namespace: namespace.to_owned(),
        resource_rules,
        non_resource_rules: vec![NonResourceRule {
            verbs: own(&["get"]),
            urls: own(&[
                "/api", "/api/*", "/apis", "/apis/*", "/healthz", "/livez", "/readyz", "/version",
            ]),
        }],
        incomplete,
        evaluation_error: incomplete.then(|| {
            "webhook authorizer \"authz.example.com\" does not support listing rules".to_owned()
        }),
    }
}
