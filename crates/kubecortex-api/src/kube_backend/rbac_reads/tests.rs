//! Provenance: `derived`. Field names and the shape of `RoleBinding`, `ClusterRole` and
//! `aggregationRule` are those of rbac.authorization.k8s.io/v1
//! (<https://kubernetes.io/docs/reference/kubernetes-api/authorization-resources/>), and the
//! built-in aggregated `view` role of the RBAC reference (read 2026-12-12). Names are fictional.

use super::*;
use kubecortex_kube::k8s_openapi::serde_json::json;
use kubecortex_kube::kube;
use kubecortex_kube::kube::core::Status;

fn from<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> T {
    serde_json::from_value(v).unwrap()
}

fn forbidden(what: &str) -> CallError {
    CallError::Kube(kube::Error::Api(Box::new(
        Status::failure(&format!("{what} is forbidden"), "Forbidden").with_code(403),
    )))
}

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn empty() -> Lists {
    Lists {
        roles: Ok(Vec::new()),
        cluster_roles: Ok(Vec::new()),
        role_bindings: Ok(Vec::new()),
        cluster_role_bindings: Ok(Vec::new()),
        service_accounts: Ok(Vec::new()),
    }
}

#[test]
fn a_rolebinding_keeps_its_namespace_role_and_named_subjects() {
    // derived: a RoleBinding names subjects (kind, name, namespace for a ServiceAccount) and a
    // roleRef (kind, name). A User or Group subject has no namespace of its own.
    let b: rbac::RoleBinding = from(json!({
        "metadata": {"name": "b", "namespace": "payments"},
        "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": "view"},
        "subjects": [
            {"kind": "ServiceAccount", "name": "gw", "namespace": "payments"},
            {"kind": "Group", "name": "oncall", "apiGroup": "rbac.authorization.k8s.io"},
            {"kind": "User", "name": "dev@example.com", "apiGroup": "rbac.authorization.k8s.io", "namespace": "ignored"}
        ]
    }));
    let got = role_binding(&b).unwrap();
    assert_eq!(got.namespace.as_deref(), Some("payments"));
    assert_eq!(got.role.kind, RoleKind::ClusterRole);
    let who: Vec<String> = got.subjects.iter().map(Subject::label).collect();
    assert_eq!(who, vec!["payments/gw", "oncall", "dev@example.com"]);
}

#[test]
fn an_aggregated_clusterrole_keeps_its_selectors_and_labels() {
    // derived: RBAC reference, "Aggregated ClusterRoles": `aggregationRule.clusterRoleSelectors`
    // is a list of label selectors; the control plane fills `rules`.
    let r: rbac::ClusterRole = from(json!({
        "metadata": {"name": "view", "labels": {"k": "v"}},
        "aggregationRule": {"clusterRoleSelectors": [
            {"matchLabels": {"rbac.authorization.k8s.io/aggregate-to-view": "true"}}]},
        "rules": [{"apiGroups": [""], "resources": ["pods"], "verbs": ["get", "list"]}]
    }));
    let got = cluster_role(&r).unwrap().unwrap();
    let selectors = got.aggregation.unwrap();
    assert_eq!(selectors.len(), 1);
    assert_eq!(
        selectors[0].labels["rbac.authorization.k8s.io/aggregate-to-view"],
        "true"
    );
    assert_eq!(got.rules[0].verbs, vec!["get", "list"]);
    assert_eq!(got.labels["k"], "v");
}

#[test]
fn an_unknown_selector_operator_is_an_error_not_a_guess() {
    let r: rbac::ClusterRole = from(json!({
        "metadata": {"name": "agg"},
        "aggregationRule": {"clusterRoleSelectors": [
            {"matchExpressions": [{"key": "x", "operator": "Gt", "values": ["1"]}]}]}
    }));
    assert!(cluster_role(&r).is_err());
}

#[test]
fn both_binding_lists_forbidden_is_a_forbidden_error_not_an_empty_answer() {
    // derived: A1. A 403 on both rolebindings and clusterrolebindings means who has access cannot
    // be shown; it is Forbidden, and never "nobody".
    let mut lists = empty();
    lists.role_bindings = Err(forbidden("rolebindings"));
    lists.cluster_role_bindings = Err(forbidden("clusterrolebindings"));
    match assemble(&ctx(), lists) {
        QueryResult::Error(e) => assert_eq!(e.kind, QueryErrorKind::Forbidden),
        other @ (QueryResult::Value(_) | QueryResult::Unsupported { .. }) => panic!("{other:?}"),
    }
}

#[test]
fn one_unreadable_list_is_named_in_a_partial_answer() {
    // derived: A1. With clusterroles forbidden the bindings are still shown and the answer says
    // which list is missing and marks it unread.
    let mut lists = empty();
    lists.cluster_roles = Err(forbidden("clusterroles"));
    match assemble(&ctx(), lists) {
        QueryResult::Value(s) => {
            assert_eq!(s.value.unread, vec![RbacKind::ClusterRoles]);
            match s.scope {
                ResultScope::Partial { missing } => {
                    assert_eq!(missing.len(), 1);
                    assert!(missing[0].starts_with("clusterroles: "), "{missing:?}");
                }
                other @ (ResultScope::Complete | ResultScope::Namespaces { .. }) => {
                    panic!("{other:?}")
                }
            }
        }
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => panic!("{other:?}"),
    }
}

#[test]
fn a_complete_read_is_complete_and_sorted() {
    let mut lists = empty();
    lists.cluster_role_bindings = Ok(vec![
        from(json!({"metadata": {"name": "z"}, "roleRef": {"kind": "ClusterRole", "name": "r"}})),
        from(json!({"metadata": {"name": "a"}, "roleRef": {"kind": "ClusterRole", "name": "r"}})),
    ]);
    let QueryResult::Value(s) = assemble(&ctx(), lists) else {
        panic!("not a value");
    };
    assert_eq!(s.scope, ResultScope::Complete);
    let names: Vec<&str> = s.value.bindings.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, vec!["a", "z"]);
}
