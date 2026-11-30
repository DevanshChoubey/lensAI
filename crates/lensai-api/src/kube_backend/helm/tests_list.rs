//! Tests for the list assembly and the per-namespace fallback (rule A1). Fictional data.
//!
//! Provenance (rule A6): `derived` from the wave plan's list rules (docs/plans/wave-6.md, "Step
//! 0: interfaces", `list_releases`): the highest revision per (namespace, name); a Secret that
//! does not decode is listed from its name and marked; a forbidden cluster-wide list falls back to
//! one list per namespace with `Partial { missing }` naming the forbidden ones; nothing readable
//! is `Forbidden`. `observed`: none (no cluster was used).

use super::assemble::Gathered;
use super::decode::Unreadable;
use super::list::{Read, list_scoped};
use super::rows::{RawRevision, newest_row};
use super::tests::{doc, pack};
use super::values::manifest_of;
use futures::executor::block_on;
use lensai_core::{
    ContextId, NamespaceScope, QueryError, QueryErrorKind, QueryResult, ReleaseList, ResultScope,
    Target,
};
use std::collections::BTreeMap;

fn good(rev: i64) -> Vec<u8> {
    pack(&doc("web", "shop", rev, "deployed"))
}

fn gathered(items: &[(&str, &str, Option<Vec<u8>>)]) -> Gathered {
    let mut g = Gathered::default();
    for (ns, secret, data) in items {
        g.add(ns, secret, data.clone());
    }
    g
}

fn error(kind: QueryErrorKind, namespace: Option<&str>) -> QueryError {
    QueryError {
        kind,
        target: Target {
            context: ContextId("c".to_owned()),
            namespace: namespace.map(str::to_owned),
            kind: "Secret".to_owned(),
            name: None,
        },
        message: "the server said no".to_owned(),
    }
}

#[test]
fn the_newest_revision_is_the_highest_and_older_ones_are_dropped() {
    // provenance: derived from the plan (highest revision per release); revisions arrive in any
    // order across pages.
    let g = gathered(&[
        (
            "shop",
            "sh.helm.release.v1.web.v2",
            Some(pack(&doc("web", "shop", 2, "superseded"))),
        ),
        ("shop", "sh.helm.release.v1.web.v10", Some(good(10))),
        (
            "shop",
            "sh.helm.release.v1.web.v9",
            Some(pack(&doc("web", "shop", 9, "superseded"))),
        ),
    ]);
    let list = g.into_list();
    assert_eq!(list.rows.len(), 1);
    assert_eq!(
        list.rows.first().map(|r| r.revision),
        Some(10),
        "10 beats 9 and 2, numerically"
    );
    assert_eq!(list.unreadable.len(), 0);
}

#[test]
fn an_unreadable_newest_revision_is_listed_and_never_replaced_by_an_older_one() {
    // provenance: derived from rule A1 and A5: revision 3 is the newest; if it does not decode
    // the release is unreadable at revision 3, not shown as the readable revision 2.
    let g = gathered(&[
        ("shop", "sh.helm.release.v1.web.v2", Some(good(2))),
        (
            "shop",
            "sh.helm.release.v1.web.v3",
            Some(b"garbage!".to_vec()),
        ),
    ]);
    let list = g.into_list();
    assert!(
        list.rows.is_empty(),
        "no row for web: its newest is unreadable"
    );
    let one = list.unreadable.first().expect("listed");
    assert_eq!((one.name.as_str(), one.revision), ("web", Some(3)));
    assert_ne!(one.reason.len(), 0);
}

#[test]
fn a_secret_with_no_release_key_or_a_bad_name_is_listed_not_dropped() {
    // provenance: derived from the plan: "A Secret that does not decode is listed from its name
    // (`sh.helm.release.v1.NAME.vN`) and marked, never dropped." One with no data, one whose
    // name is not that shape (listed by its own name, no revision).
    let g = gathered(&[
        ("a", "sh.helm.release.v1.legacy-batch.v4", None),
        ("a", "my-own-secret", Some(good(1))),
    ]);
    let list = g.into_list();
    assert_eq!(list.rows.len(), 0);
    let names: Vec<_> = list
        .unreadable
        .iter()
        .map(|u| (u.name.as_str(), u.revision))
        .collect();
    assert_eq!(
        names,
        vec![("legacy-batch", Some(4)), ("my-own-secret", None)]
    );
}

#[test]
fn rows_and_unreadable_releases_are_sorted_by_namespace_then_name() {
    // provenance: derived from rule A7 and the plan ("Sorted (namespace, name)").
    let mk = |ns: &str, name: &str| {
        (
            ns.to_owned(),
            format!("sh.helm.release.v1.{name}.v1"),
            Some(pack(&doc(name, ns, 1, "deployed"))),
        )
    };
    let mut g = Gathered::default();
    for (ns, secret, data) in [mk("zeta", "a"), mk("alpha", "z"), mk("alpha", "b")] {
        g.add(&ns, &secret, data);
    }
    let list = g.into_list();
    let order: Vec<_> = list
        .rows
        .iter()
        .map(|r| (r.namespace.as_str(), r.name.as_str()))
        .collect();
    assert_eq!(order, vec![("alpha", "b"), ("alpha", "z"), ("zeta", "a")]);
}

type Script = BTreeMap<Option<String>, Result<Vec<(String, i64)>, QueryErrorKind>>;

/// Runs `list_scoped` against a scripted API: each key is a namespace (`None` is the whole
/// cluster) and answers with releases or a failure kind.
fn run(
    scope: NamespaceScope,
    script: &Script,
    namespaces: &Result<Vec<&str>, QueryErrorKind>,
) -> QueryResult<ReleaseList> {
    let ctx = ContextId("c".to_owned());
    let list_in = |ns: Option<String>| {
        let answer = script
            .get(&ns)
            .cloned()
            .unwrap_or(Err(QueryErrorKind::Other));
        async move {
            let read: Read = match answer {
                Ok(items) => {
                    let mut g = Gathered::default();
                    for (namespace, rev) in items {
                        let secret = format!("sh.helm.release.v1.web.v{rev}");
                        g.add(
                            &namespace,
                            &secret,
                            Some(pack(&doc("web", &namespace, rev, "deployed"))),
                        );
                    }
                    Ok((g, false))
                }
                Err(kind) => Err(error(kind, ns.as_deref())),
            };
            read
        }
    };
    let names = || {
        let answer = namespaces.clone();
        async move {
            answer
                .map(|v| v.into_iter().map(str::to_owned).collect())
                .map_err(|kind| error(kind, None))
        }
    };
    block_on(list_scoped(&ctx, scope, list_in, names))
}

fn value(result: QueryResult<ReleaseList>) -> (ReleaseList, ResultScope) {
    match result {
        QueryResult::Value(s) => (s.value, s.scope),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => panic!("expected a value"),
    }
}

#[test]
fn a_cluster_wide_read_that_works_is_complete() {
    // provenance: derived from the plan: scope handling is the Secrets list's; nothing missing is
    // Complete.
    let script: Script = [(None, Ok(vec![("a".to_owned(), 1), ("b".to_owned(), 5)]))].into();
    let (list, scope) = value(run(NamespaceScope::All, &script, &Ok(vec![])));
    assert_eq!(list.rows.len(), 2);
    assert_eq!(scope, ResultScope::Complete);
}

#[test]
fn an_empty_cluster_is_an_empty_complete_list_not_an_error() {
    // provenance: derived from rule A1: "empty" is its own result, distinct from forbidden.
    let script: Script = [(None, Ok(vec![]))].into();
    let (list, scope) = value(run(NamespaceScope::All, &script, &Ok(vec![])));
    assert!(list.rows.is_empty() && list.unreadable.is_empty());
    assert_eq!(scope, ResultScope::Complete);
}

#[test]
fn a_forbidden_cluster_list_falls_back_to_namespaces_and_names_the_forbidden_ones() {
    // provenance: derived from the plan: "when the cluster-wide list is forbidden, list per
    // namespace and return Partial { missing } naming the forbidden ones".
    let script: Script = [
        (None, Err(QueryErrorKind::Forbidden)),
        (Some("a".to_owned()), Ok(vec![("a".to_owned(), 2)])),
        (Some("b".to_owned()), Err(QueryErrorKind::Forbidden)),
        (Some("c".to_owned()), Ok(vec![("c".to_owned(), 1)])),
    ]
    .into();
    let (list, scope) = value(run(NamespaceScope::All, &script, &Ok(vec!["c", "a", "b"])));
    let names: Vec<_> = list.rows.iter().map(|r| r.namespace.as_str()).collect();
    assert_eq!(names, vec!["a", "c"]);
    assert_eq!(
        scope,
        ResultScope::Partial {
            missing: vec!["b".to_owned()]
        }
    );
}

#[test]
fn a_namespace_that_failed_another_way_is_not_called_forbidden() {
    // provenance: derived from rule A1 (forbidden and connection failure are distinct results):
    // namespace b failed with a connection error, so it is named with that kind.
    let script: Script = [
        (None, Err(QueryErrorKind::Forbidden)),
        (Some("a".to_owned()), Ok(vec![("a".to_owned(), 1)])),
        (Some("b".to_owned()), Err(QueryErrorKind::ConnectionFailed)),
    ]
    .into();
    let (_, scope) = value(run(NamespaceScope::All, &script, &Ok(vec!["a", "b"])));
    assert_eq!(
        scope,
        ResultScope::Partial {
            missing: vec!["b (not read: connection failed)".to_owned()]
        }
    );
}

#[test]
fn nothing_readable_is_forbidden_not_empty() {
    // provenance: derived from the plan: "nothing readable is Forbidden".
    let script: Script = [
        (None, Err(QueryErrorKind::Forbidden)),
        (Some("a".to_owned()), Err(QueryErrorKind::Forbidden)),
        (Some("b".to_owned()), Err(QueryErrorKind::Forbidden)),
    ]
    .into();
    match run(NamespaceScope::All, &script, &Ok(vec!["a", "b"])) {
        QueryResult::Error(e) => assert_eq!(e.kind, QueryErrorKind::Forbidden),
        QueryResult::Value(_) | QueryResult::Unsupported { .. } => panic!("expected forbidden"),
    }
}

#[test]
fn when_namespaces_cannot_be_listed_either_it_is_forbidden_with_the_advice_to_choose_one() {
    // provenance: derived from rule A1: with no way to know where to look the answer is
    // Forbidden (not an empty list) and says what to do.
    let script: Script = [(None, Err(QueryErrorKind::Forbidden))].into();
    match run(
        NamespaceScope::All,
        &script,
        &Err(QueryErrorKind::Forbidden),
    ) {
        QueryResult::Error(e) => {
            assert_eq!(e.kind, QueryErrorKind::Forbidden);
            assert!(e.message.contains("Choose a namespace"));
        }
        QueryResult::Value(_) | QueryResult::Unsupported { .. } => panic!("expected forbidden"),
    }
}

#[test]
fn a_cluster_list_that_failed_for_another_reason_does_not_fall_back() {
    // provenance: derived from rule A1: only 403 falls back; a connection failure is reported
    // as it is.
    let script: Script = [(None, Err(QueryErrorKind::ConnectionFailed))].into();
    match run(NamespaceScope::All, &script, &Ok(vec!["a"])) {
        QueryResult::Error(e) => assert_eq!(e.kind, QueryErrorKind::ConnectionFailed),
        QueryResult::Value(_) | QueryResult::Unsupported { .. } => panic!("expected the failure"),
    }
}

#[test]
fn a_forbidden_single_namespace_is_forbidden_with_no_fallback() {
    // provenance: derived from the plan: the fallback is for the cluster-wide list only; asking
    // for one namespace that is forbidden is Forbidden.
    let script: Script = [(Some("a".to_owned()), Err(QueryErrorKind::Forbidden))].into();
    match run(NamespaceScope::One("a".to_owned()), &script, &Ok(vec!["a"])) {
        QueryResult::Error(e) => assert_eq!(e.kind, QueryErrorKind::Forbidden),
        QueryResult::Value(_) | QueryResult::Unsupported { .. } => panic!("expected forbidden"),
    }
}

fn raw(revision: i64, data: Option<Vec<u8>>) -> RawRevision {
    RawRevision {
        namespace: "shop".to_owned(),
        name: "web".to_owned(),
        revision,
        data,
    }
}

#[test]
fn the_newest_row_is_the_highest_revision_in_whatever_order_they_come() {
    // provenance: derived from rule A5 (bound to the revision): newest means highest number.
    let revisions = [
        raw(10, Some(good(10))),
        raw(2, Some(good(2))),
        raw(9, Some(good(9))),
    ];
    let (number, row) = newest_row(&revisions).expect("some");
    assert_eq!(number, 10);
    assert_eq!(row.expect("readable").revision, 10);
    assert!(newest_row(&[]).is_none());
}

#[test]
fn an_unreadable_newest_revision_is_its_failure_never_the_older_readable_one() {
    // provenance: derived from rule A5, as for the list: detail and `release_now` must not
    // answer with revision 2's row when revision 3 is the one that cannot be read.
    for broken in [
        None,
        Some(b"garbage".to_vec()),
        Some(pack(&doc("web", "shop", 2, "deployed"))),
    ] {
        let revisions = [raw(2, Some(good(2))), raw(3, broken)];
        let (number, row) = newest_row(&revisions).expect("some");
        assert_eq!(number, 3);
        assert!(
            row.is_err(),
            "revision 3 does not read, and the answer is not revision 2"
        );
    }
    let no_status = pack(&{
        let mut d = doc("web", "shop", 3, "deployed");
        if let Some(info) = d.get_mut("info").and_then(|i| i.as_object_mut()) {
            info.remove("status");
        }
        d
    });
    let (_, row) = newest_row(&[raw(2, Some(good(2))), raw(3, Some(no_status))]).expect("some");
    assert_eq!(row.unwrap_err(), Unreadable::NoStatus);
}

#[test]
fn an_unreadable_newest_manifest_is_an_error_the_plan_and_diff_never_work_around() {
    // provenance: derived from rule A5: the plan and the diff read the manifest of the revision
    // they were asked for; one that does not decode is an error, not another revision's text.
    assert!(manifest_of(&raw(3, Some(b"garbage".to_vec()))).is_err());
    assert!(manifest_of(&raw(3, None)).is_err());
    assert!(manifest_of(&raw(3, Some(good(3)))).is_ok());
}

#[test]
fn the_list_names_the_workloads_of_the_newest_manifest_only() {
    // derived from the plan's "pods failing" join: the workloads come from the newest revision's
    // manifest (revision 3 renders a Deployment `web`; the older revision 2 renders `old-web`),
    // and a release whose manifest does not parse is named with `None`, never an empty list.
    use super::pods::Named;
    use lensai_core::WorkloadKind;
    let with_manifest = |rev: i64, text: &str| {
        let mut d = doc("web", "shop", rev, "deployed");
        d["manifest"] = text.into();
        pack(&d)
    };
    let deployment =
        |name: &str| format!("apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: {name}\n");
    let mut broken = doc("bad", "shop", 1, "deployed");
    broken["manifest"] = "kind: [".into();
    let g = gathered(&[
        (
            "shop",
            "sh.helm.release.v1.web.v2",
            Some(with_manifest(2, &deployment("old-web"))),
        ),
        (
            "shop",
            "sh.helm.release.v1.web.v3",
            Some(with_manifest(3, &deployment("web"))),
        ),
        ("shop", "sh.helm.release.v1.bad.v1", Some(pack(&broken))),
    ]);
    let (list, named): (ReleaseList, Named) = g.into_list_named();
    assert_eq!(list.rows.len(), 2);
    assert_eq!(
        named.get(&("shop".to_owned(), "web".to_owned())),
        Some(&Some(vec![(
            WorkloadKind::Deployment,
            "shop".to_owned(),
            "web".to_owned()
        )]))
    );
    assert_eq!(
        named.get(&("shop".to_owned(), "bad".to_owned())),
        Some(&None)
    );
}
