//! Provenance: `derived`, each rule from the pages named in `super` (module docs of `rbac`) and
//! restated in the test that uses it. Read 2026-12-12:
//! RBAC reference <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>, RBAC good
//! practices <https://kubernetes.io/docs/concepts/security/rbac-good-practices/>, User
//! impersonation <https://kubernetes.io/docs/reference/access-authn-authz/user-impersonation/>.

use super::*;

fn ns(name: &str) -> GrantScope {
    GrantScope::Namespace(name.to_owned())
}

fn row(group: &str, resource: &str, verbs: &[&str], scope: GrantScope) -> MergedRule {
    MergedRule {
        api_group: group.to_owned(),
        resource: resource.to_owned(),
        names: Vec::new(),
        scope,
        verbs: verbs.iter().map(|v| (*v).to_owned()).collect(),
        via: vec!["b".to_owned()],
    }
}

fn kinds(rules: &[MergedRule]) -> Vec<FlagKind> {
    flags(rules).iter().map(|f| f.kind).collect()
}

#[test]
fn cluster_admin_raises_all_six_flags_through_wildcards() {
    // derived: cluster-admin is `*` apiGroups, `*` resources, `*` verbs. A `*` verb covers every
    // verb and `*` resources every resource (RBAC reference, "Referring to resources"), so each
    // of the six rules is met, each through a wildcard.
    let all = [row("*", "*", &["*"], GrantScope::Cluster)];
    assert_eq!(
        kinds(&all),
        vec![
            FlagKind::Wildcard,
            FlagKind::SecretsClusterWide,
            FlagKind::PodsExec,
            FlagKind::EscalateOrBind,
            FlagKind::Impersonate,
            FlagKind::NodesProxy
        ]
    );
    let found = flags(&all);
    assert!(found.iter().skip(1).all(|f| f.via_wildcard));
    assert_eq!(found[0].title(), "Wildcard");
    assert_eq!(found[1].title(), "Reads Secrets cluster-wide via wildcard");
    assert_eq!(
        found[0].explanation(),
        "Every API group, every resource and every verb in every namespace. New resource types \
         are covered the moment they exist."
    );
}

#[test]
fn a_cluster_wide_grant_says_every_namespace_and_never_also_a_single_one() {
    // derived: the task's statement: when any grant is cluster-wide the scope text is "every
    // namespace" and does not list single namespaces. Here pods/exec is granted by `*` through a
    // ClusterRoleBinding and by `edit`'s own rule in namespace "ingress".
    let rules = [
        row("*", "*", &["*"], GrantScope::Cluster),
        row("", "pods/exec", &["create"], ns("ingress")),
    ];
    let exec = flags(&rules)
        .into_iter()
        .find(|f| f.kind == FlagKind::PodsExec)
        .map(|f| f.explanation());
    let text = exec.unwrap_or_default();
    assert!(text.contains("in every namespace."), "{text}");
    assert!(!text.contains("ingress"), "{text}");
}

#[test]
fn namespace_grants_list_their_namespaces_sorted() {
    // derived: with no cluster-wide grant the flag names each namespace, once, sorted.
    let rules = [
        row("", "pods/exec", &["create"], ns("payments")),
        row("", "pods/exec", &["get"], ns("ingress")),
        row("", "pods/exec", &["create"], ns("ingress")),
    ];
    let f = flags(&rules);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].scope.words(), "namespaces ingress, payments");
    assert!(!f[0].via_wildcard);
    assert_eq!(f[0].title(), "pods/exec");
}

#[test]
fn a_wildcard_in_one_namespace_does_not_reach_cluster_scoped_resources_or_every_secret() {
    // derived: a RoleBinding grants inside its namespace only (RBAC reference), and users,
    // groups, nodes and clusterroles are cluster-scoped, so only a ClusterRoleBinding reaches
    // them. A `*` rule bound in "payments" therefore raises the wildcard flag, pods/exec,
    // escalate/bind (on namespaced `roles`) and impersonate (on namespaced `serviceaccounts`),
    // in that namespace, and neither the cluster-wide Secrets flag nor nodes/proxy.
    let rules = [row("*", "*", &["*"], ns("payments"))];
    let f = flags(&rules);
    assert_eq!(
        f.iter().map(|f| f.kind).collect::<Vec<_>>(),
        vec![
            FlagKind::Wildcard,
            FlagKind::PodsExec,
            FlagKind::EscalateOrBind,
            FlagKind::Impersonate
        ]
    );
    assert!(f.iter().all(|f| f.scope.words() == "namespace payments"));
}

#[test]
fn reading_secrets_cluster_wide_needs_a_cluster_wide_core_secrets_read() {
    // derived: good practices: `get`, `list` and `watch` on Secrets reveal contents. The flag is
    // "cluster-wide", so a namespace grant, another API group, a write-only verb or a rule limited
    // by resourceNames (RBAC reference: limited to the named objects) does not raise it.
    let secrets = |g: &str, v: &[&str], s: GrantScope| row(g, "secrets", v, s);
    for verb in ["get", "list", "watch"] {
        assert_eq!(
            kinds(&[secrets("", &[verb], GrantScope::Cluster)]),
            vec![FlagKind::SecretsClusterWide],
            "{verb}"
        );
    }
    assert_eq!(kinds(&[secrets("", &["get"], ns("a"))]).len(), 0);
    assert_eq!(
        kinds(&[secrets("apps", &["get"], GrantScope::Cluster)]).len(),
        0
    );
    assert_eq!(
        kinds(&[secrets("", &["create", "delete"], GrantScope::Cluster)]).len(),
        0
    );
    let mut named = secrets("", &["get"], GrantScope::Cluster);
    named.names = vec!["one".to_owned()];
    assert_eq!(kinds(&[named]).len(), 0);
    // Not through a wildcard: the title has no "via wildcard".
    let f = flags(&[secrets("", &["get"], GrantScope::Cluster)]);
    assert_eq!(f[0].title(), "Reads Secrets cluster-wide");
}

#[test]
fn pods_exec_is_create_or_get_on_the_core_subresource() {
    // derived: exec is requested as `create` on pods/exec, and a websocket upgrade is authorized
    // as `get` (good practices, nodes/proxy section: websocket GET "only requires authorization
    // of the get verb"); `list` does not run a command. The core group only. `*/exec` is a
    // subresource wildcard of the authorizer (pending: not found in the pages read; kept because
    // not flagging it would understate a grant), and the title says it came through a wildcard.
    assert_eq!(
        kinds(&[row("", "pods/exec", &["create"], ns("a"))]),
        vec![FlagKind::PodsExec]
    );
    assert_eq!(
        kinds(&[row("", "pods/exec", &["get"], ns("a"))]),
        vec![FlagKind::PodsExec]
    );
    assert_eq!(kinds(&[row("", "pods/exec", &["list"], ns("a"))]).len(), 0);
    assert_eq!(kinds(&[row("", "pods", &["create"], ns("a"))]).len(), 0);
    assert_eq!(
        kinds(&[row("apps", "pods/exec", &["create"], ns("a"))]).len(),
        0
    );
    let f = flags(&[row("", "*/exec", &["create"], ns("a"))]);
    assert_eq!(f.len(), 1);
    assert!(f[0].via_wildcard);
}

#[test]
fn escalate_and_bind_are_on_roles_or_clusterroles_of_the_rbac_group() {
    // derived: RBAC reference, "Restrictions on role creation or update": the verb `escalate` on
    // `roles` or `clusterroles` in `rbac.authorization.k8s.io`; `bind` likewise on the role
    // referenced. Another group does not count. `clusterroles` is cluster-scoped, so a
    // namespace grant of it raises nothing, while `roles` does in a namespace.
    let rbac = "rbac.authorization.k8s.io";
    assert_eq!(
        kinds(&[row(rbac, "clusterroles", &["bind"], GrantScope::Cluster)]),
        vec![FlagKind::EscalateOrBind]
    );
    assert_eq!(
        kinds(&[row(rbac, "roles", &["escalate"], ns("a"))]),
        vec![FlagKind::EscalateOrBind]
    );
    assert_eq!(
        kinds(&[row(rbac, "clusterroles", &["bind"], ns("a"))]).len(),
        0
    );
    assert_eq!(kinds(&[row("", "roles", &["bind"], ns("a"))]).len(), 0);
    assert_eq!(kinds(&[row(rbac, "roles", &["get"], ns("a"))]).len(), 0);
}

#[test]
fn impersonate_is_on_core_users_groups_or_serviceaccounts() {
    // derived: User impersonation page: a ClusterRole with apiGroups [""], resources ["users",
    // "groups", "serviceaccounts"], verbs ["impersonate"]. users and groups are cluster-scoped.
    for resource in ["users", "groups"] {
        assert_eq!(
            kinds(&[row("", resource, &["impersonate"], GrantScope::Cluster)]),
            vec![FlagKind::Impersonate]
        );
        assert_eq!(
            kinds(&[row("", resource, &["impersonate"], ns("a"))]).len(),
            0
        );
    }
    assert_eq!(
        kinds(&[row("", "serviceaccounts", &["impersonate"], ns("a"))]),
        vec![FlagKind::Impersonate]
    );
    assert_eq!(
        kinds(&[row("", "users", &["get"], GrantScope::Cluster)]).len(),
        0
    );
}

#[test]
fn nodes_proxy_is_any_request_verb_on_the_cluster_scoped_subresource() {
    // derived: good practices: "get permission on nodes/proxy is not a read-only permission": it
    // reaches the kubelet API. The kubelet maps GET, POST, PUT, PATCH and DELETE to get, create,
    // update, patch and delete; list and watch are not kubelet requests. nodes is cluster-scoped.
    for verb in ["get", "create", "update", "patch", "delete"] {
        assert_eq!(
            kinds(&[row("", "nodes/proxy", &[verb], GrantScope::Cluster)]),
            vec![FlagKind::NodesProxy],
            "{verb}"
        );
    }
    let reads = row("", "nodes/proxy", &["list", "watch"], GrantScope::Cluster);
    assert_eq!(kinds(&[reads]).len(), 0);
    assert_eq!(kinds(&[row("", "nodes/proxy", &["get"], ns("a"))]).len(), 0);
    assert_eq!(
        kinds(&[row("", "nodes", &["get"], GrantScope::Cluster)]).len(),
        0
    );
}

#[test]
fn a_wildcard_only_in_the_verbs_or_only_in_the_group_is_named_as_such() {
    // derived: RBAC reference: `*` may stand for all verbs, all resources or all API groups, and
    // a rule that names resourceNames is limited, so it is not broad.
    let f = flags(&[row("apps", "deployments", &["*"], ns("a"))]);
    assert_eq!(f[0].kind, FlagKind::Wildcard);
    assert_eq!(
        f[0].explanation(),
        "Every verb in namespace a. New resource types are covered the moment they exist."
    );
    let f = flags(&[row("*", "pods", &["get"], ns("a"))]);
    assert!(
        f[0].explanation()
            .starts_with("Every API group in namespace a.")
    );
    let mut named = row("", "*", &["get"], ns("a"));
    named.names = vec!["x".to_owned()];
    assert_eq!(flags(&[named]).len(), 0);
    assert_eq!(flags(&[]).len(), 0);
}
