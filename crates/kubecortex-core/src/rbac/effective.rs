//! Effective rules: every rule of every role a subject is bound to, merged per API group,
//! resource, resource names and scope, with the bindings each came from.

use super::model::{
    BindingKind, PolicyRule, RbacBinding, RbacKind, RbacObjects, RoleDef, RoleKind, RoleRef,
    Subject, SubjectKind,
};
use super::review::RulesReview;
use std::collections::{BTreeMap, BTreeSet};

/// Where a rule applies. A `ClusterRoleBinding` grants in every namespace; a `RoleBinding` only in
/// its own, whatever kind of role it names (RBAC reference, "`RoleBinding` and `ClusterRoleBinding`").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GrantScope {
    /// Every namespace (and cluster-scoped resources).
    Cluster,
    /// One namespace.
    Namespace(String),
}

impl GrantScope {
    /// `cluster-wide` or `namespace payments`.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Cluster => "cluster-wide".to_owned(),
            Self::Namespace(ns) => format!("namespace {ns}"),
        }
    }
}

/// One merged rule: the verbs granted on one resource of one API group in one scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedRule {
    /// The API group; `""` is the core group, `*` every group.
    pub api_group: String,
    /// The resource (`pods`, `pods/exec`, `*`).
    pub resource: String,
    /// `resourceNames`; empty means every object.
    pub names: Vec<String>,
    /// Where it applies.
    pub scope: GrantScope,
    /// The verbs, in the order get, list, watch, create, update, patch, delete, others, `*`.
    pub verbs: Vec<String>,
    /// The bindings that give it, sorted; empty when the source is not known (a review).
    pub via: Vec<String>,
}

/// A non-resource URL rule, merged per URL and scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlRule {
    /// The URL (`/healthz`, `/api/*`).
    pub url: String,
    /// The verbs.
    pub verbs: Vec<String>,
    /// Where it applies.
    pub scope: GrantScope,
    /// The bindings that give it; empty when not known.
    pub via: Vec<String>,
}

/// Why a binding's role contributes no rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnresolvedWhy {
    /// The role list could not be read, so its rules are not known.
    NotRead,
    /// The role list was read and the role is not in it: the binding grants nothing.
    DoesNotExist,
}

/// A binding whose role gave no rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// The binding's name.
    pub binding: String,
    /// The role it names.
    pub role: RoleRef,
    /// Why there are no rules.
    pub why: UnresolvedWhy,
}

/// What a subject can do, computed from RBAC objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    /// The bindings that name the subject, in the order read.
    pub bindings: Vec<RbacBinding>,
    /// The merged resource rules: cluster-wide first, then by group and resource.
    pub rules: Vec<MergedRule>,
    /// The merged non-resource URL rules.
    pub urls: Vec<UrlRule>,
    /// Bindings whose role gave no rules.
    pub unresolved: Vec<Unresolved>,
}

fn names_subject(binding: &RbacBinding, who: &Subject) -> bool {
    binding.subjects.iter().any(|s| {
        s.kind == who.kind
            && s.name == who.name
            && (who.kind != SubjectKind::ServiceAccount || s.namespace == who.namespace)
    })
}

/// The role a binding names. A `RoleBinding` finds a Role in its own namespace; a
/// `ClusterRoleBinding` may only name a `ClusterRole`.
#[must_use]
pub fn find_role<'a>(
    objects: &'a RbacObjects,
    role: &RoleRef,
    binding_namespace: Option<&str>,
) -> Option<&'a RoleDef> {
    objects.roles.iter().find(|r| {
        r.kind == role.kind
            && r.name == role.name
            && match role.kind {
                RoleKind::ClusterRole => true,
                RoleKind::Role => {
                    binding_namespace.is_some() && r.namespace.as_deref() == binding_namespace
                }
            }
    })
}

const VERB_ORDER: [&str; 7] = [
    "get", "list", "watch", "create", "update", "patch", "delete",
];

fn verb_key(verb: &str) -> (u8, usize, String) {
    if verb == "*" {
        return (2, 0, String::new());
    }
    match VERB_ORDER.iter().position(|v| *v == verb) {
        Some(i) => (0, i, String::new()),
        None => (1, 0, verb.to_owned()),
    }
}

fn sorted_verbs(set: &BTreeSet<String>) -> Vec<String> {
    let mut verbs: Vec<String> = set.iter().cloned().collect();
    verbs.sort_by_key(|v| verb_key(v));
    verbs
}

type Key = (String, String, Vec<String>, GrantScope);
type Acc = BTreeMap<Key, (BTreeSet<String>, BTreeSet<String>)>;

fn add_rule(acc: &mut Acc, rule: &PolicyRule, scope: &GrantScope, via: Option<&str>) {
    let mut names = rule.resource_names.clone();
    names.sort();
    for group in &rule.api_groups {
        for resource in &rule.resources {
            let entry = acc
                .entry((
                    group.clone(),
                    resource.clone(),
                    names.clone(),
                    scope.clone(),
                ))
                .or_default();
            entry.0.extend(rule.verbs.iter().cloned());
            entry.1.extend(via.map(str::to_owned));
        }
    }
}

fn finish(acc: Acc) -> Vec<MergedRule> {
    let mut rules: Vec<MergedRule> = acc
        .into_iter()
        .map(
            |((api_group, resource, names, scope), (verbs, via))| MergedRule {
                api_group,
                resource,
                names,
                scope,
                verbs: sorted_verbs(&verbs),
                via: via.into_iter().collect(),
            },
        )
        .collect();
    rules.sort_by(|a, b| {
        (&a.scope, &a.api_group, &a.resource, &a.names).cmp(&(
            &b.scope,
            &b.api_group,
            &b.resource,
            &b.names,
        ))
    });
    rules
}

type UrlAcc = BTreeMap<(String, GrantScope), (BTreeSet<String>, BTreeSet<String>)>;

fn add_urls(acc: &mut UrlAcc, rule: &PolicyRule, scope: &GrantScope, via: Option<&str>) {
    for url in &rule.non_resource_urls {
        let entry = acc.entry((url.clone(), scope.clone())).or_default();
        entry.0.extend(rule.verbs.iter().cloned());
        entry.1.extend(via.map(str::to_owned));
    }
}

fn finish_urls(acc: UrlAcc) -> Vec<UrlRule> {
    let mut urls: Vec<UrlRule> = acc
        .into_iter()
        .map(|((url, scope), (verbs, via))| UrlRule {
            url,
            verbs: sorted_verbs(&verbs),
            scope,
            via: via.into_iter().collect(),
        })
        .collect();
    urls.sort_by(|a, b| (&a.scope, &a.url).cmp(&(&b.scope, &b.url)));
    urls
}

/// What `subject` is granted by the bindings in `objects`. Only bindings that name the subject
/// directly count: groups a user or `ServiceAccount` belongs to are not added (the cluster does
/// not know a user's groups, and the screen says so).
#[must_use]
pub fn effective(subject: &Subject, objects: &RbacObjects) -> Effective {
    let bindings: Vec<RbacBinding> = objects
        .bindings
        .iter()
        .filter(|b| names_subject(b, subject))
        .cloned()
        .collect();
    let (mut acc, mut urls, mut unresolved) = (Acc::new(), BTreeMap::new(), Vec::new());
    for b in &bindings {
        let scope = match (b.kind, &b.namespace) {
            (BindingKind::RoleBinding, Some(ns)) => GrantScope::Namespace(ns.clone()),
            (BindingKind::ClusterRoleBinding, _) | (BindingKind::RoleBinding, None) => {
                GrantScope::Cluster
            }
        };
        // A ClusterRoleBinding cannot name a Role (RBAC reference): that binding grants nothing.
        let found = match (b.kind, b.role.kind) {
            (BindingKind::ClusterRoleBinding, RoleKind::Role) => None,
            (BindingKind::RoleBinding | BindingKind::ClusterRoleBinding, _) => {
                find_role(objects, &b.role, b.namespace.as_deref())
            }
        };
        let Some(role) = found else {
            let list = match b.role.kind {
                RoleKind::Role => RbacKind::Roles,
                RoleKind::ClusterRole => RbacKind::ClusterRoles,
            };
            unresolved.push(Unresolved {
                binding: b.name.clone(),
                role: b.role.clone(),
                why: if objects.is_unread(list) {
                    UnresolvedWhy::NotRead
                } else {
                    UnresolvedWhy::DoesNotExist
                },
            });
            continue;
        };
        for rule in &role.rules {
            add_rule(&mut acc, rule, &scope, Some(&b.name));
            add_urls(&mut urls, rule, &scope, Some(&b.name));
        }
    }
    Effective {
        bindings,
        rules: finish(acc),
        urls: finish_urls(urls),
        unresolved,
    }
}

/// The rules of a `SelfSubjectRulesReview`, in the shape the flags and the table take. The answer
/// says what applies in the namespace asked and not where it comes from, so every rule is scoped
/// to that namespace and has no source binding.
#[must_use]
pub fn merge_review(review: &RulesReview) -> (Vec<MergedRule>, Vec<UrlRule>) {
    let scope = GrantScope::Namespace(review.namespace.clone());
    let (mut acc, mut urls) = (Acc::new(), BTreeMap::new());
    for r in &review.resource_rules {
        add_rule(
            &mut acc,
            &PolicyRule {
                api_groups: r.api_groups.clone(),
                resources: r.resources.clone(),
                resource_names: r.resource_names.clone(),
                verbs: r.verbs.clone(),
                non_resource_urls: Vec::new(),
            },
            &scope,
            None,
        );
    }
    for r in &review.non_resource_rules {
        add_urls(
            &mut urls,
            &PolicyRule {
                verbs: r.verbs.clone(),
                non_resource_urls: r.urls.clone(),
                ..PolicyRule::default()
            },
            &scope,
            None,
        );
    }
    (finish(acc), finish_urls(urls))
}

/// The rules of one role as the pane lists them: merged like a subject's, in the role's own scope
/// (a Role's namespace, cluster-wide for a `ClusterRole`) and with no source binding.
#[must_use]
pub fn role_rules(role: &RoleDef) -> (Vec<MergedRule>, Vec<UrlRule>) {
    let scope = match &role.namespace {
        Some(ns) => GrantScope::Namespace(ns.clone()),
        None => GrantScope::Cluster,
    };
    let (mut acc, mut urls) = (Acc::new(), BTreeMap::new());
    for rule in &role.rules {
        add_rule(&mut acc, rule, &scope, None);
        add_urls(&mut urls, rule, &scope, None);
    }
    (finish(acc), finish_urls(urls))
}

/// A `ClusterRole` an aggregated role takes its rules from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregatedFrom {
    /// Its name.
    pub name: String,
    /// The labels of the role the selectors name, as `key=value`.
    pub labels: Vec<String>,
}

/// The `ClusterRoles` an aggregated `ClusterRole`'s selectors match (RBAC reference, "Aggregated
/// `ClusterRoles`"): every other `ClusterRole` whose labels satisfy any
/// `clusterRoleSelector`. Empty for a role that is not aggregated.
#[must_use]
pub fn aggregated_from(role: &RoleDef, objects: &RbacObjects) -> Vec<AggregatedFrom> {
    let Some(selectors) = &role.aggregation else {
        return Vec::new();
    };
    let wanted: BTreeSet<&String> = selectors.iter().flat_map(|s| s.labels.keys()).collect();
    objects
        .roles
        .iter()
        .filter(|r| r.kind == RoleKind::ClusterRole && r.name != role.name)
        .filter(|r| selectors.iter().any(|s| s.matches(&r.labels)))
        .map(|r| AggregatedFrom {
            name: r.name.clone(),
            labels: r
                .labels
                .iter()
                .filter(|(k, _)| wanted.contains(k))
                .map(|(k, v)| format!("{k}={v}"))
                .collect(),
        })
        .collect()
}
