//! Broad-access flags: six closed rules over the merged rules. A flag describes what rules
//! allow; it never says the access is wrong.
//!
//! Each rule is stated with its derivation (read 2026-12-12, see the module docs of
//! [`super`]):
//! - Wildcard: a `*` in verbs, resources or API groups (RBAC reference, "Referring to resources";
//!   good practices: it also covers types created later).
//! - Reads Secrets cluster-wide: `get`, `list` or `watch` on core `secrets` through a
//!   `ClusterRoleBinding` (good practices: `list` and `watch` reveal contents too).
//! - `pods/exec`: `create` or `get` on core `pods/exec`, in any scope.
//! - escalate or bind: `escalate` or `bind` on `roles` or `clusterroles` of
//!   `rbac.authorization.k8s.io` (RBAC reference). `clusterroles` is cluster-scoped, so only a
//!   `ClusterRoleBinding` reaches it.
//! - impersonate: `impersonate` on core `users`, `groups` (cluster-scoped) or `serviceaccounts`
//!   (User impersonation page).
//! - `nodes/proxy`: `get`, `create`, `update`, `patch` or `delete` on core `nodes/proxy`
//!   (cluster-scoped; good practices: `get` already reaches the kubelet API).
//!
//! A rule that names `resourceNames` is limited to those objects and is not broad. A wildcard
//! covers a target through `*` in the resource, `*` in the verbs or `*` in the API group.

use super::effective::{GrantScope, MergedRule};
use std::collections::BTreeSet;

/// Which broad access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FlagKind {
    /// A wildcard in verbs, resources or API groups.
    Wildcard,
    /// Read of Secrets through a `ClusterRoleBinding`.
    SecretsClusterWide,
    /// `pods/exec`.
    PodsExec,
    /// `escalate` or `bind`.
    EscalateOrBind,
    /// `impersonate`.
    Impersonate,
    /// `nodes/proxy`.
    NodesProxy,
}

/// Where a flag's grants reach. Any cluster-wide grant makes it every namespace, and then no single
/// namespace is listed beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlagScope {
    /// At least one grant is cluster-wide.
    EveryNamespace,
    /// Only these namespaces, sorted.
    Namespaces(Vec<String>),
}

impl FlagScope {
    /// `every namespace`, `namespace payments` or `namespaces ingress, payments`.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::EveryNamespace => "every namespace".to_owned(),
            Self::Namespaces(list) if list.len() == 1 => format!("namespace {}", list.join("")),
            Self::Namespaces(list) => format!("namespaces {}", list.join(", ")),
        }
    }
}

/// One flag found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    /// Which.
    pub kind: FlagKind,
    /// Every grant that raises it comes through a wildcard.
    pub via_wildcard: bool,
    /// Where it reaches.
    pub scope: FlagScope,
    /// For [`FlagKind::Wildcard`]: which of API group, resource and verb carry `*`.
    pub wild: (bool, bool, bool),
    /// The bindings that give it, sorted; empty when not known.
    pub via: Vec<String>,
}

impl Flag {
    /// The chip text.
    #[must_use]
    pub fn title(&self) -> String {
        let wild = if self.via_wildcard && self.kind != FlagKind::Wildcard {
            " via wildcard"
        } else {
            ""
        };
        match self.kind {
            FlagKind::Wildcard => "Wildcard".to_owned(),
            FlagKind::SecretsClusterWide => format!("Reads Secrets cluster-wide{wild}"),
            FlagKind::PodsExec => format!("pods/exec{wild}"),
            FlagKind::EscalateOrBind => format!("escalate or bind{wild}"),
            FlagKind::Impersonate => format!("impersonate{wild}"),
            FlagKind::NodesProxy => format!("nodes/proxy{wild}"),
        }
    }

    /// What the grant allows, in a sentence.
    #[must_use]
    pub fn explanation(&self) -> String {
        let scope = self.scope.words();
        match self.kind {
            FlagKind::Wildcard => {
                let (groups, resources, verbs) = self.wild;
                let parts: Vec<&str> = [
                    (groups, "API group"),
                    (resources, "resource"),
                    (verbs, "verb"),
                ]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, w)| w)
                .collect();
                let list = match parts.as_slice() {
                    [one] => format!("Every {one}"),
                    [first, second] => format!("Every {first} and every {second}"),
                    [first, second, third] => {
                        format!("Every {first}, every {second} and every {third}")
                    }
                    _ => "A wildcard".to_owned(),
                };
                format!("{list} in {scope}. New resource types are covered the moment they exist.")
            }
            FlagKind::SecretsClusterWide => "Can read every Secret in every namespace, including \
                service account tokens and registry credentials. Values are not shown here."
                .to_owned(),
            FlagKind::PodsExec => format!(
                "Can run commands inside pods in {scope}. That reaches whatever the pod's service \
                 account and mounted Secrets allow."
            ),
            FlagKind::EscalateOrBind => {
                format!("Can grant itself permissions it does not hold, in {scope}.")
            }
            FlagKind::Impersonate => format!(
                "Can act as another user, group or service account, with that identity's \
                 permissions, in {scope}."
            ),
            FlagKind::NodesProxy => "Reaches the kubelet API on any node, including exec and \
                logs of every pod on it, which the API server authorizes as nodes/proxy."
                .to_owned(),
        }
    }
}

/// What a flag looks for: a resource of an API group, the verbs that matter, and whether only a
/// cluster-wide grant reaches it.
struct Target {
    group: &'static str,
    resource: &'static str,
    verbs: &'static [&'static str],
    cluster_only: bool,
}

const RBAC: &str = "rbac.authorization.k8s.io";
const READ: &[&str] = &["get", "list", "watch"];

const fn t(
    group: &'static str,
    resource: &'static str,
    verbs: &'static [&'static str],
    cluster_only: bool,
) -> Target {
    Target {
        group,
        resource,
        verbs,
        cluster_only,
    }
}

const SECRETS: [Target; 1] = [t("", "secrets", READ, true)];
const EXEC: [Target; 1] = [t("", "pods/exec", &["create", "get"], false)];
const ESCALATE: [Target; 2] = [
    t(RBAC, "roles", &["escalate", "bind"], false),
    t(RBAC, "clusterroles", &["escalate", "bind"], true),
];
const IMPERSONATE: [Target; 3] = [
    t("", "users", &["impersonate"], true),
    t("", "groups", &["impersonate"], true),
    t("", "serviceaccounts", &["impersonate"], false),
];
const PROXY: [Target; 1] = [t(
    "",
    "nodes/proxy",
    &["get", "create", "update", "patch", "delete"],
    true,
)];

fn group_matches(rule: &MergedRule, group: &str) -> bool {
    rule.api_group == "*" || rule.api_group == group
}

/// `*`, the exact resource, or `*/subresource` for a subresource.
fn resource_matches(rule: &MergedRule, resource: &str) -> bool {
    if rule.resource == "*" || rule.resource == resource {
        return true;
    }
    match (rule.resource.strip_prefix("*/"), resource.split_once('/')) {
        (Some(sub), Some((_, wanted))) => sub == wanted,
        _ => false,
    }
}

fn is_wild(rule: &MergedRule) -> bool {
    rule.api_group == "*"
        || rule.resource == "*"
        || rule.resource.starts_with("*/")
        || rule.verbs.iter().any(|v| v == "*")
}

fn covering<'a>(rules: &'a [MergedRule], targets: &[Target]) -> Vec<&'a MergedRule> {
    rules
        .iter()
        .filter(|r| r.names.is_empty())
        .filter(|r| {
            targets.iter().any(|t| {
                group_matches(r, t.group)
                    && resource_matches(r, t.resource)
                    && (!t.cluster_only || r.scope == GrantScope::Cluster)
                    && r.verbs
                        .iter()
                        .any(|v| v == "*" || t.verbs.contains(&v.as_str()))
            })
        })
        .collect()
}

fn scope_of(rules: &[&MergedRule]) -> FlagScope {
    if rules.iter().any(|r| r.scope == GrantScope::Cluster) {
        return FlagScope::EveryNamespace;
    }
    let set: BTreeSet<String> = rules
        .iter()
        .filter_map(|r| match &r.scope {
            GrantScope::Namespace(ns) => Some(ns.clone()),
            GrantScope::Cluster => None,
        })
        .collect();
    FlagScope::Namespaces(set.into_iter().collect())
}

fn flag(kind: FlagKind, found: &[&MergedRule]) -> Option<Flag> {
    if found.is_empty() {
        return None;
    }
    let via: BTreeSet<String> = found.iter().flat_map(|r| r.via.iter().cloned()).collect();
    Some(Flag {
        kind,
        via_wildcard: found.iter().all(|r| is_wild(r)),
        scope: scope_of(found),
        wild: (
            found.iter().any(|r| r.api_group == "*"),
            found.iter().any(|r| r.resource == "*"),
            found.iter().any(|r| r.verbs.iter().any(|v| v == "*")),
        ),
        via: via.into_iter().collect(),
    })
}

/// The broad-access flags of `rules`, in a fixed order (wildcard, Secrets, `pods/exec`, escalate
/// or bind, impersonate, `nodes/proxy`).
#[must_use]
pub fn flags(rules: &[MergedRule]) -> Vec<Flag> {
    let wild: Vec<&MergedRule> = rules
        .iter()
        .filter(|r| r.names.is_empty())
        .filter(|r| r.api_group == "*" || r.resource == "*" || r.verbs.iter().any(|v| v == "*"))
        .collect();
    [
        flag(FlagKind::Wildcard, &wild),
        flag(FlagKind::SecretsClusterWide, &covering(rules, &SECRETS)),
        flag(FlagKind::PodsExec, &covering(rules, &EXEC)),
        flag(FlagKind::EscalateOrBind, &covering(rules, &ESCALATE)),
        flag(FlagKind::Impersonate, &covering(rules, &IMPERSONATE)),
        flag(FlagKind::NodesProxy, &covering(rules, &PROXY)),
    ]
    .into_iter()
    .flatten()
    .collect()
}
