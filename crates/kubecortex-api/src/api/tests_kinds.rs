//! Tests for the generic lists: the Roles merge (rules A1, A2, A7) and the fixture's scripts.
//! Expected values come from the design mock's `KINDS` table (`design/mock/index.html`) or are
//! derived by hand in the test.
#![cfg(feature = "fixtures")]

use super::merge::merge_lists;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, Watch};
use crate::FixtureBackend;
use kubecortex_core::{
    Access, Cell, ContextId, Freshness, KindList, KindRow, NamespaceScope, QueryError,
    QueryErrorKind, QueryResult, ResourceKind, ResultScope, Snapshot, Target, Tone,
};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

fn demo_api() -> Api {
    api_over(Arc::new(FixtureBackend::demo_dropping_after(
        Duration::from_hours(1),
    )))
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// The latest list once `ready` accepts it.
fn settled(
    watch: &Watch<KindRow>,
    ready: impl Fn(&QueryResult<Vec<KindRow>>) -> bool,
) -> Arc<QueryResult<Vec<KindRow>>> {
    wait_until(|| watch.latest().is_some_and(|r| ready(&r)));
    watch.latest().unwrap()
}

fn names(rows: &[KindRow]) -> Vec<(Option<&str>, &str)> {
    rows.iter()
        .map(|r| (r.namespace.as_deref(), r.name.as_str()))
        .collect()
}

#[test]
fn roles_merge_sorts_by_namespace_then_name_with_cluster_wide_first() {
    // provenance: the mock's `roles` rows are payments-readers (payments), deploy-bot-admin
    // (ClusterRoleBinding, no namespace) and checkout-edit (checkout). Derived order: a missing
    // namespace sorts before any namespace, then checkout, then payments.
    let api = demo_api();
    let watch = api.watch_kind(&ctx("staging-eu"), KindList::Roles, NamespaceScope::All);
    let result = settled(
        &watch,
        |r| matches!(r, QueryResult::Value(s) if s.value.len() == 3),
    );
    let QueryResult::Value(snapshot) = result.as_ref() else {
        panic!("expected a value: {result:?}");
    };
    assert_eq!(
        names(&snapshot.value),
        vec![
            (None, "deploy-bot-admin"),
            (Some("checkout"), "checkout-edit"),
            (Some("payments"), "payments-readers"),
        ]
    );
    assert_eq!(snapshot.scope, ResultScope::Complete);
    assert_eq!(snapshot.freshness, Freshness::Live);
    // The cluster-wide row keeps its own kind: the screen never has to guess it.
    assert_eq!(
        snapshot.value[0].kind,
        Some(ResourceKind::ClusterRoleBinding)
    );
    assert_eq!(snapshot.value[1].kind, Some(ResourceKind::RoleBinding));
}

#[test]
fn a_forbidden_cluster_role_binding_makes_roles_partial_and_names_it() {
    // provenance: derived from rule A1: a forbidden half is never an empty half. prod-payments'
    // script lets RoleBindings through and forbids ClusterRoleBindings.
    let api = demo_api();
    let watch = api.watch_kind(&ctx("prod-payments"), KindList::Roles, NamespaceScope::All);
    // The merge first reports "still connecting"; wait for the forbidden answer, not for the
    // first Partial.
    let result = settled(&watch, |r| {
        matches!(r, QueryResult::Value(s) if matches!(&s.scope,
            ResultScope::Partial { missing } if missing.iter().any(|m| m.contains("forbidden"))))
    });
    let QueryResult::Value(snapshot) = result.as_ref() else {
        panic!("expected a value: {result:?}");
    };
    assert_eq!(
        names(&snapshot.value),
        vec![
            (Some("checkout"), "checkout-edit"),
            (Some("payments"), "payments-readers"),
        ],
        "the readable half, and no invented row for the forbidden half"
    );
    let ResultScope::Partial { missing } = &snapshot.scope else {
        panic!("expected a partial scope");
    };
    assert_eq!(missing.len(), 1);
    assert!(missing[0].starts_with("ClusterRoleBinding"), "{missing:?}");
    assert!(missing[0].contains("forbidden"), "{missing:?}");
}

fn row(kind: ResourceKind, namespace: Option<&str>, name: &str) -> KindRow {
    KindRow {
        kind: Some(kind),
        name: name.to_owned(),
        namespace: namespace.map(str::to_owned),
        created: None,
        cells: vec![Cell::Text(name.to_owned())],
    }
}

fn value(rows: Vec<KindRow>, freshness: Freshness) -> Arc<QueryResult<Vec<KindRow>>> {
    Arc::new(QueryResult::Value(Snapshot {
        value: rows,
        freshness,
        scope: ResultScope::Complete,
    }))
}

fn forbidden(kind: ResourceKind) -> Arc<QueryResult<Vec<KindRow>>> {
    Arc::new(QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ctx("c"),
            namespace: None,
            kind: kind.as_str().to_owned(),
            name: None,
        },
        message: "no".to_owned(),
    }))
}

#[test]
fn merge_sorts_ties_on_namespace_and_name_by_kind() {
    // provenance: derived from the doc of merge_lists: the key is (namespace, name, kind), and
    // ResourceKind declares RoleBinding before ClusterRoleBinding.
    let live = Freshness::Live;
    let parts = [
        (
            ResourceKind::RoleBinding,
            Some(value(
                vec![row(ResourceKind::RoleBinding, Some("a"), "x")],
                live,
            )),
        ),
        (
            ResourceKind::ClusterRoleBinding,
            Some(value(
                vec![row(ResourceKind::ClusterRoleBinding, Some("a"), "x")],
                live,
            )),
        ),
    ];
    let Some(QueryResult::Value(merged)) = merge_lists(&parts) else {
        panic!("expected a value");
    };
    let kinds: Vec<_> = merged.value.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![
            Some(ResourceKind::RoleBinding),
            Some(ResourceKind::ClusterRoleBinding)
        ]
    );
}

#[test]
fn merge_takes_the_least_fresh_freshness() {
    // provenance: derived from rule A2: a merged list is as stale as its stalest half; stale
    // beats snapshot beats live.
    let t = |s| UNIX_EPOCH + Duration::from_secs(s);
    let cases = [
        (
            Freshness::Live,
            Freshness::Stale { since: t(5) },
            Freshness::Stale { since: t(5) },
        ),
        (
            Freshness::Live,
            Freshness::Snapshot { at: t(7) },
            Freshness::Snapshot { at: t(7) },
        ),
        (
            Freshness::Snapshot { at: t(7) },
            Freshness::Stale { since: t(9) },
            Freshness::Stale { since: t(9) },
        ),
        (
            Freshness::Stale { since: t(9) },
            Freshness::Stale { since: t(5) },
            Freshness::Stale { since: t(5) },
        ),
    ];
    for (a, b, expected) in cases {
        let parts = [
            (ResourceKind::RoleBinding, Some(value(Vec::new(), a))),
            (ResourceKind::ClusterRoleBinding, Some(value(Vec::new(), b))),
        ];
        let Some(QueryResult::Value(merged)) = merge_lists(&parts) else {
            panic!("expected a value");
        };
        assert_eq!(merged.freshness, expected, "{a:?} with {b:?}");
    }
}

#[test]
fn merge_waits_while_nothing_is_readable_and_a_part_connects() {
    // provenance: derived from rule A1: with one half forbidden and the other still connecting
    // there is nothing to show yet, and no error either.
    let parts = [
        (ResourceKind::RoleBinding, None),
        (
            ResourceKind::ClusterRoleBinding,
            Some(forbidden(ResourceKind::ClusterRoleBinding)),
        ),
    ];
    assert!(merge_lists(&parts).is_none());
}

#[test]
fn merge_with_a_connecting_half_is_partial_naming_it() {
    // provenance: derived from rule A1: a half that has not reported is named, not skipped.
    let parts = [
        (
            ResourceKind::RoleBinding,
            Some(value(
                vec![row(ResourceKind::RoleBinding, Some("a"), "x")],
                Freshness::Live,
            )),
        ),
        (ResourceKind::ClusterRoleBinding, None),
    ];
    let Some(QueryResult::Value(merged)) = merge_lists(&parts) else {
        panic!("expected a value");
    };
    assert_eq!(
        merged.scope,
        ResultScope::Partial {
            missing: vec!["ClusterRoleBinding: still connecting".to_owned()]
        }
    );
}

#[test]
fn merge_with_both_halves_forbidden_is_an_error_naming_both() {
    // provenance: derived from rule A1: nothing readable and nothing connecting is a typed
    // error, never an empty list.
    let parts = [
        (
            ResourceKind::RoleBinding,
            Some(forbidden(ResourceKind::RoleBinding)),
        ),
        (
            ResourceKind::ClusterRoleBinding,
            Some(forbidden(ResourceKind::ClusterRoleBinding)),
        ),
    ];
    let Some(QueryResult::Error(error)) = merge_lists(&parts) else {
        panic!("expected an error");
    };
    assert_eq!(error.kind, QueryErrorKind::Forbidden);
    assert!(error.message.contains("RoleBinding") && error.message.contains("ClusterRoleBinding"));
}

#[test]
fn a_partial_list_keeps_its_rows_and_says_what_is_missing() {
    // provenance: the mock's `netpol` rows minus those in ledger-sync (allow-ledger-db-egress),
    // which the prod-payments script says it may not read.
    let api = demo_api();
    let watch = api.watch_kind(
        &ctx("prod-payments"),
        KindList::NetworkPolicies,
        NamespaceScope::All,
    );
    let result = settled(&watch, |_| true);
    let QueryResult::Value(snapshot) = result.as_ref() else {
        panic!("expected a value: {result:?}");
    };
    assert_eq!(
        names(&snapshot.value),
        vec![
            (Some("payments"), "payments-default-deny"),
            (Some("payments"), "allow-checkout-to-gateway")
        ]
    );
    assert_eq!(
        snapshot.scope,
        ResultScope::Partial {
            missing: vec!["namespace ledger-sync".to_owned()]
        }
    );
}

#[test]
fn a_forbidden_list_is_a_typed_error_not_an_empty_list() {
    // provenance: derived from rule A1; prod-payments' script forbids Services.
    let api = demo_api();
    let watch = api.watch_kind(
        &ctx("prod-payments"),
        KindList::Services,
        NamespaceScope::All,
    );
    let result = settled(&watch, |_| true);
    let QueryResult::Error(error) = result.as_ref() else {
        panic!("expected an error: {result:?}");
    };
    assert_eq!(error.kind, QueryErrorKind::Forbidden);
}

#[test]
fn a_list_without_a_script_is_unsupported() {
    // provenance: derived from rule A1: the fixture says it has no script, never an empty list.
    let api = demo_api();
    let watch = api.watch_kind(&ctx("kind-dev"), KindList::Jobs, NamespaceScope::All);
    let result = settled(&watch, |_| true);
    assert!(
        matches!(result.as_ref(), QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}

#[test]
fn a_namespace_scope_keeps_only_that_namespaces_rows() {
    // provenance: the mock's `jobs` rows in `payments`: only db-migrate-7-0-0.
    let api = demo_api();
    let watch = api.watch_kind(
        &ctx("staging-eu"),
        KindList::Jobs,
        NamespaceScope::One("payments".to_owned()),
    );
    let result = settled(&watch, |_| true);
    let QueryResult::Value(snapshot) = result.as_ref() else {
        panic!("expected a value: {result:?}");
    };
    assert_eq!(
        names(&snapshot.value),
        vec![(Some("payments"), "db-migrate-7-0-0")]
    );
}

#[test]
fn the_failed_job_is_a_bad_status_and_the_stateful_set_is_not_ready() {
    // provenance: the mock's `jobs` row db-migrate-7-0-0 is `0/1`, `Failed`; the `statefulsets`
    // row fraud-score is `1/2`. The converter sets the tones, not the screen (rule C5).
    let api = demo_api();
    let jobs = api.watch_kind(&ctx("staging-eu"), KindList::Jobs, NamespaceScope::All);
    let sets = api.watch_kind(
        &ctx("staging-eu"),
        KindList::StatefulSets,
        NamespaceScope::All,
    );
    let jobs = settled(&jobs, |_| true);
    let sets = settled(&sets, |_| true);
    let (QueryResult::Value(jobs), QueryResult::Value(sets)) = (jobs.as_ref(), sets.as_ref())
    else {
        panic!("expected values");
    };
    let failed = jobs
        .value
        .iter()
        .find(|r| r.name == "db-migrate-7-0-0")
        .unwrap();
    // provenance: derived: a failed job's unfinished completions are bad, as its status is.
    assert_eq!(
        failed.cells[2],
        Cell::Count {
            have: 0,
            want: 1,
            tone: Tone::Bad
        }
    );
    assert_eq!(
        failed.cells[4],
        Cell::Status {
            tone: Tone::Bad,
            label: "Failed".to_owned()
        }
    );
    // provenance: design/mock/index.html KINDS paints fraud-score 1/2 red (any shortfall).
    let fraud = sets.value.iter().find(|r| r.name == "fraud-score").unwrap();
    assert_eq!(
        fraud.cells[2],
        Cell::Count {
            have: 1,
            want: 2,
            tone: Tone::Bad
        }
    );
}

#[test]
fn every_row_has_one_cell_per_column() {
    // provenance: the mock's `KINDS` column lists, as pinned in kubecortex-core (kinds.rs): a row of
    // any list has exactly as many cells as the list has columns.
    let api = demo_api();
    for list in KindList::ALL {
        let watch = api.watch_kind(&ctx("staging-eu"), list, NamespaceScope::All);
        let result = settled(
            &watch,
            |r| matches!(r, QueryResult::Value(s) if !s.value.is_empty()),
        );
        let QueryResult::Value(snapshot) = result.as_ref() else {
            panic!("{list:?}: {result:?}");
        };
        for row in &snapshot.value {
            assert_eq!(
                row.cells.len(),
                list.columns().len(),
                "{list:?} {}",
                row.name
            );
        }
    }
}

#[test]
fn discovery_lists_the_mock_groups_with_the_constraint_forbidden() {
    // provenance: the mock's CRD_GROUPS: six groups; policy.example.com holds one kind,
    // `Constraint forbidden`; every other kind is listable.
    let api = demo_api();
    let QueryResult::Value(found) = wait_ticket(api.discover(&ctx("staging-eu"))) else {
        panic!("expected a value");
    };
    let groups: Vec<_> = found.value.iter().map(|g| g.group.as_str()).collect();
    assert_eq!(
        groups,
        vec![
            "argoproj.io",
            "cert-manager.io",
            "external-secrets.io",
            "gateway.networking.k8s.io",
            "monitoring.example.com",
            "policy.example.com",
        ]
    );
    for group in &found.value {
        for kind in &group.kinds {
            let expected = if kind.kind == "Constraint" {
                Access::Forbidden
            } else {
                Access::Listable
            };
            assert_eq!(kind.access, expected, "{}", kind.kind);
        }
    }
}

#[test]
fn custom_instances_carry_their_own_columns() {
    // provenance: the mock's CRD detail table: Name, Namespace, Ready, Age; rows shop-tls and
    // api-tls (ingress) and dash-tls (monitoring, not ready).
    let api = demo_api();
    let QueryResult::Value(found) = wait_ticket(api.discover(&ctx("staging-eu"))) else {
        panic!("expected a value");
    };
    let certificate = found
        .value
        .iter()
        .flat_map(|g| g.kinds.iter())
        .find(|k| k.kind == "Certificate")
        .unwrap()
        .clone();
    let watch = api.watch_custom(&ctx("staging-eu"), certificate, NamespaceScope::All);
    wait_until(|| watch.latest().is_some());
    let latest = watch.latest().unwrap();
    let QueryResult::Value(snapshot) = latest.as_ref() else {
        panic!("expected a value: {latest:?}");
    };
    let list = &snapshot.value[0];
    assert_eq!(list.columns, vec!["Name", "Namespace", "Ready", "Age"]);
    let dash = list.rows.iter().find(|r| r.name == "dash-tls").unwrap();
    assert_eq!(
        dash.cells[2],
        Cell::Status {
            tone: Tone::Bad,
            label: "False".to_owned()
        }
    );
}

#[test]
fn a_cluster_scoped_list_ignores_a_namespace_scope() {
    // provenance: the mock's `roles` and `pv` rows. A cluster-scoped kind has no namespace, so a
    // namespace scope must not hide it: Roles in `payments` still lists the cluster-wide
    // deploy-bot-admin next to payments-readers, and Volumes lists both mock rows.
    let api = demo_api();
    let one = NamespaceScope::One("payments".to_owned());
    let roles = api.watch_kind(&ctx("staging-eu"), KindList::Roles, one.clone());
    let roles = settled(
        &roles,
        |r| matches!(r, QueryResult::Value(s) if s.value.len() == 2),
    );
    let QueryResult::Value(roles) = roles.as_ref() else {
        panic!("expected a value");
    };
    assert_eq!(
        names(&roles.value),
        vec![
            (None, "deploy-bot-admin"),
            (Some("payments"), "payments-readers")
        ]
    );
    let volumes = api.watch_kind(&ctx("staging-eu"), KindList::Volumes, one);
    let volumes = settled(&volumes, |_| true);
    let QueryResult::Value(volumes) = volumes.as_ref() else {
        panic!("expected a value");
    };
    let got: Vec<_> = volumes.value.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(got, vec!["pvc-3f2a91c0", "pvc-77b0d1e4"]);
}

#[test]
fn the_autoscalers_cpu_cell_is_a_status_and_on_target_is_ok() {
    // provenance: design/mock/index.html `hpa` rows: checkout-api 41% / 70% and cart-worker
    // 18% / 70%, both under their 70% target, so `Ok` (a toned status, as the converter makes it).
    let api = demo_api();
    let watch = api.watch_kind(
        &ctx("staging-eu"),
        KindList::Autoscalers,
        NamespaceScope::All,
    );
    let result = settled(&watch, |_| true);
    let QueryResult::Value(rows) = result.as_ref() else {
        panic!("expected values");
    };
    let cpu = |name: &str| rows.value.iter().find(|r| r.name == name).unwrap().cells[5].clone();
    let ok = |label: &str| Cell::Status {
        tone: Tone::Ok,
        label: label.to_owned(),
    };
    assert_eq!(cpu("checkout-api"), ok("41% / 70%"));
    assert_eq!(cpu("cart-worker"), ok("18% / 70%"));
}

fn detail_of(kind: ResourceKind, namespace: &str, name: &str) -> kubecortex_core::KindDetail {
    let api = demo_api();
    let target = kubecortex_core::ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some(namespace.to_owned()),
        kind,
        name: name.to_owned(),
    };
    let result = wait_ticket(api.get_kind_detail(&target));
    let QueryResult::Value(snapshot) = result else {
        panic!("expected a detail, got {result:?}");
    };
    snapshot.value
}

#[test]
fn the_demo_service_endpoints_carry_the_mocks_addresses_and_the_tls_link_its_expiry() {
    // provenance: design/mock/index.html `kindDetail` for services: each endpoint line is
    // "<ready word> 10.42.<node>.<17 + restarts> <pod>", with `node` the pod's index in NODES
    // (checkout-api-7d9f8c6b5-2xkqp is on node 0, 0 restarts: 10.42.0.17). For ingresses: "Secret
    // <name>-tls, expires in 31 days".
    let service = detail_of(ResourceKind::Service, "checkout", "checkout-api");
    let endpoints = service
        .sections
        .iter()
        .find(|s| s.title == "Endpoints")
        .unwrap();
    let kubecortex_core::SectionBody::Links(links) = &endpoints.body else {
        panic!("endpoints are links");
    };
    assert_ne!(links.len(), 0);
    let first = links.iter().find(|l| l.label.ends_with("2xkqp"));
    assert_eq!(
        first.and_then(|l| l.detail.as_deref()),
        Some("10.42.0.17"),
        "{links:?}"
    );
    assert!(links.iter().all(|l| l.detail.is_some()));
    let ingress = detail_of(ResourceKind::Ingress, "ingress", "shop");
    let tls = ingress.sections.iter().find(|s| s.title == "TLS").unwrap();
    let kubecortex_core::SectionBody::Links(links) = &tls.body else {
        panic!("tls is links");
    };
    assert_eq!(links[0].label, "shop-tls");
    assert_eq!(links[0].detail.as_deref(), Some("expires in 31 days"));
}
