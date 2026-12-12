// Fixture-backed tests of the Permissions tickets and views (Wave 40). Provenance: `derived`. The
// demo objects are the mock's (`W40_SUBJ`, `W40_BIND`, `W40_ROLE`); every expected flag is worked
// out here by hand from the roles' rules and the binding kinds, with the rules of
// `kubecortex_core::rbac` (RBAC reference, RBAC good practices, User impersonation page; read
// 2026-12-12): a RoleBinding grants inside its namespace, a ClusterRoleBinding everywhere.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::FixtureBackend;
use kubecortex_core::{
    ContextId, FlagKind, QueryError, QueryErrorKind, QueryResult, RbacObjects, RoleKind, RoleRef,
    Subject, SubjectKind, Target, aggregated_from, find_role,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn objects(api: &crate::Api) -> RbacObjects {
    match wait_ticket(api.permission_objects(&staging())) {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => panic!("{other:?}"),
    }
}

fn subject(kind: SubjectKind, ns: Option<&str>, name: &str) -> Subject {
    Subject {
        kind,
        name: name.to_owned(),
        namespace: ns.map(str::to_owned),
    }
}

fn kinds(api: &crate::Api, o: &RbacObjects, who: &Subject) -> Vec<FlagKind> {
    api.access_of(o, who).flags.iter().map(|f| f.kind).collect()
}

#[test]
fn deploy_bot_has_three_bindings_and_all_six_flags() {
    // derived: deploy-bot is bound by ClusterRoleBinding deploy-bot-admin to cluster-admin (`*`
    // groups, resources and verbs), by RoleBinding deploy-bot-ingress (edit, namespace ingress)
    // and by deploy-bot-leases (Role leader-election, kube-system): 3 bindings, as the Service
    // accounts list says. cluster-admin's wildcards meet every one of the six rules.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let o = objects(&api);
    let bot = subject(
        SubjectKind::ServiceAccount,
        Some("kube-system"),
        "deploy-bot",
    );
    let view = api.access_of(&o, &bot);
    assert_eq!(view.effective.bindings.len(), 3);
    assert_eq!(
        view.flags.iter().map(|f| f.kind).collect::<Vec<_>>(),
        vec![
            FlagKind::Wildcard,
            FlagKind::SecretsClusterWide,
            FlagKind::PodsExec,
            FlagKind::EscalateOrBind,
            FlagKind::Impersonate,
            FlagKind::NodesProxy
        ]
    );
    // edit gives pods/exec in "ingress" too, yet the cluster-wide grant makes the text say so once.
    let exec = view
        .flags
        .iter()
        .find(|f| f.kind == FlagKind::PodsExec)
        .unwrap();
    assert_eq!(exec.scope.words(), "every namespace");
}

#[test]
fn the_other_demo_subjects_have_the_flags_their_roles_give() {
    // derived, per subject:
    // - payments-gateway: view (get/list/watch, no Secrets) and one named ConfigMap, in payments:
    //   none.
    // - checkout-api: one named ConfigMap in checkout: none.
    // - group checkout-devs: edit in checkout: Secrets are read and written there only (a
    //   namespace grant is not cluster-wide) and pods/exec is create: pods/exec only.
    // - group security-audit: ClusterRoleBinding to a role that reads secrets, impersonates users
    //   and groups and gets nodes/proxy: Secrets, impersonate and nodes/proxy.
    // - user dev@example.com: view cluster-wide, no verbs beyond get/list/watch: none.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let o = objects(&api);
    let sa = |ns, n| subject(SubjectKind::ServiceAccount, Some(ns), n);
    assert_eq!(
        kinds(&api, &o, &sa("payments", "payments-gateway")).len(),
        0
    );
    assert_eq!(kinds(&api, &o, &sa("checkout", "checkout-api")).len(), 0);
    let devs = subject(SubjectKind::Group, None, "checkout-devs");
    assert_eq!(kinds(&api, &o, &devs), vec![FlagKind::PodsExec]);
    let flag = &api.access_of(&o, &devs).flags[0];
    assert_eq!(flag.scope.words(), "namespace checkout");
    assert_eq!(
        kinds(
            &api,
            &o,
            &subject(SubjectKind::Group, None, "security-audit")
        ),
        vec![
            FlagKind::SecretsClusterWide,
            FlagKind::Impersonate,
            FlagKind::NodesProxy
        ]
    );
    assert_eq!(
        kinds(
            &api,
            &o,
            &subject(SubjectKind::User, None, "dev@example.com")
        )
        .len(),
        0
    );
}

#[test]
fn the_picker_lists_serviceaccounts_users_and_groups() {
    // derived: 3 ServiceAccounts, groups payments-oncall, checkout-devs, security-audit and user
    // dev@example.com: 7 subjects, as the mock's picker.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    assert_eq!(objects(&api).subjects().len(), 7);
}

#[test]
fn the_aggregated_roles_name_the_clusterroles_their_selectors_match() {
    // derived: the demo's `view` selects aggregate-to-view=true, carried by system:aggregate-to-view,
    // ledger-crds-view and metrics-view; `edit` selects aggregate-to-edit=true, carried by
    // system:aggregate-to-edit, ledger-crds-edit and `view` itself (RBAC reference: view and
    // edit are aggregated and `view` feeds `edit`). A role that is not aggregated lists none.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let o = objects(&api);
    let role = |n: &str| {
        find_role(
            &o,
            &RoleRef {
                kind: RoleKind::ClusterRole,
                name: n.to_owned(),
            },
            None,
        )
        .unwrap()
    };
    let names = |n: &str| -> Vec<String> {
        aggregated_from(role(n), &o)
            .into_iter()
            .map(|f| f.name)
            .collect()
    };
    assert_eq!(
        names("view"),
        [
            "ledger-crds-view",
            "metrics-view",
            "system:aggregate-to-view"
        ]
    );
    assert_eq!(
        names("edit"),
        ["ledger-crds-edit", "system:aggregate-to-edit", "view"]
    );
    assert_eq!(names("cluster-admin").len(), 0);
}

#[test]
fn a_refused_binding_list_stays_forbidden_through_the_ticket() {
    // derived: A1. A scripted 403 on the bindings reaches the screen as a Forbidden error.
    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| {
        s.objects = Some(QueryResult::Error(QueryError {
            kind: QueryErrorKind::Forbidden,
            target: Target {
                context: staging(),
                namespace: None,
                kind: "rolebindings".to_owned(),
                name: None,
            },
            message: "rolebindings is forbidden".to_owned(),
        }));
    });
    let api = api_over(Arc::new(backend));
    match wait_ticket(api.permission_objects(&staging())) {
        QueryResult::Error(e) => assert_eq!(e.kind, QueryErrorKind::Forbidden),
        other @ (QueryResult::Value(_) | QueryResult::Unsupported { .. }) => panic!("{other:?}"),
    }
}

#[test]
fn my_permissions_reviews_one_namespace_and_carries_incomplete() {
    // derived: SelfSubjectRulesReview answers for the namespace asked. dev@example.com holds view
    // cluster-wide (dev-readonly) and, as a member of payments-oncall, view in payments (but the
    // review does not say which binding). In checkout only the cluster-wide view applies; either
    // way pods are get, list and watch. Scripted incomplete: the flag and the error pass through
    // untouched.
    let backend = Arc::new(FixtureBackend::demo());
    let api = api_over(backend.clone());
    let QueryResult::Value(review) = wait_ticket(api.my_rules(&staging(), "checkout")) else {
        panic!("no review");
    };
    assert!(!review.value.incomplete);
    let view = api.review_view(&review.value);
    let pods = view
        .rules
        .iter()
        .find(|r| r.resource == "pods" && r.api_group.is_empty())
        .unwrap();
    assert_eq!(pods.verbs, ["get", "list", "watch"]);
    assert_eq!(pods.scope.words(), "namespace checkout");
    assert_eq!(pods.via.len(), 0);
    assert_eq!(view.flags.len(), 0);
    backend.script_rbac(|s| s.review_incomplete = true);
    let QueryResult::Value(review) = wait_ticket(api.my_rules(&staging(), "payments")) else {
        panic!("no review");
    };
    assert!(review.value.incomplete);
    assert_eq!(
        review.value.evaluation_error.as_deref(),
        Some("webhook authorizer \"authz.example.com\" does not support listing rules")
    );
}

#[test]
fn the_identity_is_the_servers_answer() {
    // derived: SelfSubjectReview returns the user info the API server holds: here the demo's
    // dev@example.com with payments-oncall and system:authenticated.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let QueryResult::Value(id) = wait_ticket(api.my_identity(&staging())) else {
        panic!("no identity");
    };
    assert_eq!(id.value.username, "dev@example.com");
    assert_eq!(id.value.groups, ["payments-oncall", "system:authenticated"]);
}
