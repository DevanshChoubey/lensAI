//! Wave 23: several namespaces at once. One watch or read per namespace, merged into one result
//! that says what each namespace is.
//!
//! provenance for the whole module: derived from design/mock/NOTES.md "Wave 23" (Z2 to Z6 and the
//! engine note) and rules A1, A2, A7 and D4.
#![cfg(feature = "fixtures")]

use super::several::{Answer, merge_namespaces};
use super::several_rows::JoinNamespaces;
use super::test_support::{Spy, api_over_fixture, ctx};
use super::test_support_free::{wait_ticket, wait_until};
use super::{Api, Watch};
use crate::{FixtureBackend, Gate, NamespaceFault, Scenario, Step, fixture_backend, fixture_epoch};
use kubecortex_core::{
    Freshness, GatewayKind, KindList, NamespacePart, NamespaceScope, PartState, PodRow, QueryError,
    QueryErrorKind, QueryResult, ReadScope, ResultScope, Snapshot, Target,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn scope(names: &[&str]) -> NamespaceScope {
    NamespaceScope::of(names.iter().map(|n| (*n).to_owned()).collect()).unwrap()
}

fn pod(namespace: &str, name: &str) -> PodRow {
    let age = Duration::from_hours(1);
    fixture_backend::pod(namespace, name, "Running", (1, 1), 0, None, age)
}

/// checkout has two pods, payments one, ledger-sync one and "other" one that nobody asks for.
fn api(faults: &[(&str, NamespaceFault)]) -> (Api, Arc<Spy>) {
    let pods = vec![
        pod("checkout", "cart"),
        pod("checkout", "web"),
        pod("ledger-sync", "api"),
        pod("other", "secret-project"),
        pod("payments", "api"),
    ];
    let scenario = Scenario {
        pods: vec![Step::Rows(pods, ResultScope::Complete)],
        namespace_faults: faults
            .iter()
            .map(|(ns, f)| ((*ns).to_owned(), f.clone()))
            .collect::<BTreeMap<_, _>>(),
        ..Scenario::default()
    };
    let info = fixture_backend::context_info("staging-eu", "kubeconfig", true);
    api_over_fixture(FixtureBackend::new(vec![(info, scenario)]))
}

const THREE: [&str; 3] = ["payments", "checkout", "ledger-sync"];

fn rows(watch: &Watch<PodRow>) -> Vec<String> {
    match watch.latest().as_deref() {
        Some(QueryResult::Value(s)) => s
            .value
            .iter()
            .map(|p| format!("{}/{}", p.namespace, p.name))
            .collect(),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => Vec::new(),
    }
}

fn part<'a>(scope: &'a ResultScope, ns: &str) -> &'a PartState {
    let ResultScope::Namespaces { parts } = scope else {
        panic!("expected one state per namespace, got {scope:?}");
    };
    &parts.iter().find(|p| p.namespace == ns).unwrap().state
}

fn latest(watch: &Watch<PodRow>) -> Snapshot<Vec<PodRow>> {
    match watch.latest().as_deref() {
        Some(QueryResult::Value(s)) => s.clone(),
        other @ (Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None) => {
            panic!("expected a list, got {other:?}")
        }
    }
}

#[test]
fn three_live_namespaces_are_one_complete_live_list_in_the_clusters_order() {
    let (api, _) = api(&[]);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    wait_until(|| rows(&watch).len() == 4);
    let got = latest(&watch);
    assert_eq!(
        (&got.scope, got.freshness),
        (&ResultScope::Complete, Freshness::Live)
    );
    // The same rows in the same order as the whole cluster's list without the other namespaces.
    let all = api.watch_pods(&ctx("staging-eu"), NamespaceScope::All);
    wait_until(|| rows(&all).len() == 5);
    let mut of_all = rows(&all);
    of_all.retain(|r| !r.starts_with("other/"));
    assert_eq!(rows(&watch), of_all);
}

// Rule D4: every part is cancelled, and no watch is ever opened on the whole cluster.
#[test]
fn dropping_the_watch_stops_every_namespace() {
    let (api, spy) = api(&[]);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    let expected = THREE.map(|n| ReadScope::One(n.to_owned()));
    assert_eq!(*spy.live_pods.lock().unwrap(), expected);
    wait_until(|| rows(&watch).len() == 4);
    drop(watch);
    wait_until(|| spy.live_pods.lock().unwrap().is_empty());
}

#[test]
fn a_refused_namespace_leaves_the_rows_of_the_others_and_is_named() {
    let (api, _) = api(&[("payments", NamespaceFault::Refused)]);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    wait_until(|| {
        rows(&watch).len() == 3
            && matches!(
                part(&latest(&watch).scope, "payments"),
                PartState::Failed { .. }
            )
    });
    let got = latest(&watch);
    assert_eq!(
        rows(&watch),
        ["checkout/cart", "checkout/web", "ledger-sync/api"]
    );
    assert_eq!(got.scope.missing().unwrap(), ["payments: forbidden"]);
    assert!(got.scope.is_partial() && got.freshness.is_live());
    // No derived count takes the list for the whole.
    assert_eq!(crate::pods_not_ready(watch.latest().as_deref()), None);
}

#[test]
fn a_stale_namespace_keeps_its_rows_and_only_it_is_stale() {
    let (api, _) = api(&[("payments", NamespaceFault::Dropped)]);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    wait_until(|| {
        watch.latest().is_some_and(|r| {
        matches!(r.as_ref(), QueryResult::Value(s) if !s.freshness.is_live() && s.value.len() == 4)
    })
    });
    let got = latest(&watch);
    // The fixture's clock stands still at the epoch.
    let since = fixture_epoch();
    assert_eq!(got.freshness, Freshness::Stale { since });
    let answered = |freshness| PartState::Answered {
        freshness,
        missing: Vec::new(),
    };
    assert_eq!(
        *part(&got.scope, "payments"),
        answered(Freshness::Stale { since })
    );
    assert_eq!(*part(&got.scope, "checkout"), answered(Freshness::Live));
    // Nothing is left out: the rows are there, only old.
    assert!(!got.scope.is_partial());
    assert_eq!(crate::pods_not_ready(watch.latest().as_deref()), None);
}

#[test]
fn a_namespace_that_has_not_answered_is_connecting_until_it_does() {
    let gate = Gate::new();
    let (api, _) = api(&[("payments", NamespaceFault::Silent(gate.clone()))]);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    wait_until(|| rows(&watch).len() == 3);
    let got = latest(&watch);
    assert_eq!(*part(&got.scope, "payments"), PartState::Connecting);
    assert_eq!(got.scope.missing().unwrap(), ["payments: no answer yet"]);
    gate.open();
    wait_until(|| rows(&watch).len() == 4);
    assert_eq!(latest(&watch).scope, ResultScope::Complete);
}

#[test]
fn all_refused_is_a_refusal_and_never_an_empty_list() {
    let faults = THREE.map(|n| (n, NamespaceFault::Refused));
    let (api, _) = api(&faults);
    let watch = api.watch_pods(&ctx("staging-eu"), scope(&THREE));
    wait_until(|| watch.latest().is_some());
    let result = watch.latest().unwrap();
    let QueryResult::Error(error) = result.as_ref() else {
        panic!("expected a refusal, got {result:?}");
    };
    assert_eq!(
        (error.kind, &error.target.namespace),
        (QueryErrorKind::Forbidden, &None)
    );
    for ns in THREE {
        assert!(error.message.contains(ns), "{}", error.message);
    }
}

fn value(ns: &str, freshness: Freshness) -> Answer<Vec<PodRow>> {
    let list = Snapshot {
        value: vec![pod(ns, "a")],
        freshness,
        scope: ResultScope::Complete,
    };
    (ns.to_owned(), Some(Arc::new(QueryResult::Value(list))))
}

fn failed(ns: &str, kind: QueryErrorKind) -> Answer<Vec<PodRow>> {
    let target = Target {
        context: ctx("staging-eu"),
        namespace: Some(ns.to_owned()),
        kind: "Pod".to_owned(),
        name: None,
    };
    let error = QueryError {
        kind,
        target,
        message: "no".to_owned(),
    };
    (ns.to_owned(), Some(Arc::new(QueryResult::Error(error))))
}

#[test]
fn a_refusal_is_only_said_when_every_namespace_refused() {
    let kind = |answers: &[Answer<Vec<PodRow>>]| match merge_namespaces(answers) {
        Some(QueryResult::Error(e)) => Some(e.kind),
        Some(QueryResult::Value(_) | QueryResult::Unsupported { .. }) | None => None,
    };
    let refused = failed("a", QueryErrorKind::Forbidden);
    let down = failed("b", QueryErrorKind::ConnectionFailed);
    assert_eq!(
        kind(&[refused.clone(), failed("b", QueryErrorKind::Forbidden)]),
        Some(QueryErrorKind::Forbidden)
    );
    assert_eq!(
        kind(&[refused.clone(), down]),
        Some(QueryErrorKind::ConnectionFailed)
    );
    // One refused and one silent is still connecting, not a refusal.
    assert!(merge_namespaces(&[refused, ("b".to_owned(), None)]).is_none());
}

#[test]
fn a_stale_part_a_refused_one_and_a_silent_one_are_each_said() {
    let since = SystemTime::UNIX_EPOCH;
    let answers = [
        value("a", Freshness::Live),
        value("b", Freshness::Stale { since }),
        failed("c", QueryErrorKind::Forbidden),
        ("d".to_owned(), None),
    ];
    let Some(QueryResult::Value(got)) = merge_namespaces(&answers) else {
        panic!("expected rows");
    };
    let ResultScope::Namespaces { parts } = &got.scope else {
        panic!("expected parts");
    };
    let answered: Vec<_> = parts.iter().filter(|p| p.state.answered()).collect();
    let names = |parts: &[&NamespacePart]| {
        parts
            .iter()
            .map(|p| p.namespace.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&answered), ["a", "b"]);
    assert_eq!(
        got.scope.missing().unwrap(),
        ["c: forbidden", "d: no answer yet"]
    );
    assert_eq!(
        (got.value.len(), got.freshness),
        (2, Freshness::Stale { since })
    );
}

#[test]
fn when_every_namespace_dropped_the_whole_list_is_stale_since_the_first() {
    let at = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
    let stale = |s| Freshness::Stale { since: at(s) };
    let merged = merge_namespaces(&[value("a", stale(9)), value("b", stale(5))]);
    let Some(QueryResult::Value(got)) = merged else {
        panic!("expected rows");
    };
    assert_eq!(
        (got.freshness, got.scope),
        (stale(5), ResultScope::Complete)
    );
}

/// The complete rows of a result, when it has some.
fn complete<T: Clone>(watch: &Watch<T>) -> Option<Vec<T>> {
    match watch.latest().as_deref() {
        Some(QueryResult::Value(s)) if s.scope == ResultScope::Complete => Some(s.value.clone()),
        Some(QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_))
        | None => None,
    }
}

/// `some` is a watch of payments and checkout, `all` of the whole cluster: the same rows,
/// without the other namespaces'.
fn same<T: Clone + PartialEq + std::fmt::Debug>(
    some: &Watch<T>,
    all: &Watch<T>,
    namespace: impl Fn(&T) -> Option<String>,
) {
    wait_until(|| complete(some).is_some() && complete(all).is_some());
    let mut expected = complete(all).unwrap();
    let before = expected.len();
    expected.retain(|r| namespace(r).is_none_or(|ns| ns == "payments" || ns == "checkout"));
    assert!(!expected.is_empty() && expected.len() <= before);
    // The mock's lists are ordered by hand, so the order is left to the tests of the merge.
    let sorted = |rows: Vec<T>| {
        let mut words: Vec<String> = rows.iter().map(|r| format!("{r:?}")).collect();
        words.sort();
        words
    };
    assert_eq!(sorted(complete(some).unwrap()), sorted(expected));
}

#[test]
fn every_list_gives_the_rows_of_its_namespaces_once_and_no_other() {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let api = super::test_support_free::api_over(Arc::new(backend));
    let c = ctx("staging-eu");
    let (two, all) = (scope(&["payments", "checkout"]), NamespaceScope::All);
    let open = |s: &NamespaceScope| api.watch_deployments(&c, s.clone());
    same(&open(&two), &open(&all), |r| Some(r.namespace.clone()));
    let open = |s: &NamespaceScope| api.watch_secrets(&c, s.clone());
    same(&open(&two), &open(&all), |r| Some(r.namespace.clone()));
    // Roles is two kinds, one of them cluster-scoped; Volumes has no namespaces at all. Neither
    // repeats a row.
    for list in [KindList::Jobs, KindList::Roles, KindList::Volumes] {
        let open = |s: &NamespaceScope| api.watch_kind(&c, list, s.clone());
        same(&open(&two), &open(&all), |r| r.namespace.clone());
    }
    let topology = api.watch_topology(&c, two.clone());
    wait_until(|| complete(&topology).is_some());
    // One set of inputs, with the workloads of both namespaces.
    let inputs = complete(&topology).unwrap();
    let [inputs] = inputs.as_slice() else {
        panic!("expected one element, got {}", inputs.len());
    };
    for ns in ["payments", "checkout"] {
        assert!(inputs.workloads.iter().any(|w| w.namespace == ns), "{ns}");
    }
    assert!(inputs.workloads.iter().all(|w| two.covers(&w.namespace)));
}

#[test]
fn events_of_several_namespaces_are_newest_first() {
    let at = |s| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
    let event = |ns: &str, seen| kubecortex_core::EventRow {
        namespace: ns.to_owned(),
        involved: ("Pod".to_owned(), "a".to_owned()),
        event_type: kubecortex_core::EventType::Normal,
        reason: "Pulled".to_owned(),
        message: String::new(),
        count: 1,
        first_seen: None,
        last_seen: at(seen),
    };
    let joined = <Vec<_> as JoinNamespaces>::join(vec![
        vec![event("b", 9), event("b", 2)],
        vec![event("a", 7), event("a", 2)],
    ]);
    let got: Vec<_> = joined
        .iter()
        .map(|e| (e.namespace.as_str(), e.last_seen))
        .collect();
    assert_eq!(
        got,
        [("b", at(9)), ("a", at(7)), ("a", at(2)), ("b", at(2))]
    );
}

#[test]
fn a_custom_kind_is_one_list_of_its_namespaces() {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let api = super::test_support_free::api_over(Arc::new(backend));
    let c = ctx("staging-eu");
    let QueryResult::Value(found) = wait_ticket(api.discover(&c)) else {
        panic!("expected the custom kinds");
    };
    let mut kinds = found.value.iter().flat_map(|g| g.kinds.iter());
    let certificate = kinds.find(|k| k.kind == "Certificate").unwrap();
    let names: Vec<String> = vec!["monitoring".into(), "ingress".into()];
    let open = |s: NamespaceScope| {
        let watch = api.watch_custom(&c, certificate.clone(), s);
        // The first answer may hold one namespace only.
        wait_until(|| complete(&watch).is_some());
        match complete(&watch).unwrap().as_slice() {
            [list] => list.clone(),
            lists => panic!("expected one list, got {}", lists.len()),
        }
    };
    let (some, all) = (
        open(NamespaceScope::of(names.clone()).unwrap()),
        open(NamespaceScope::All),
    );
    let mut expected = all.rows;
    expected.retain(|r| r.namespace.as_ref().is_some_and(|ns| names.contains(ns)));
    // A cluster sends them sorted; the mock's order is by hand.
    expected.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    assert_eq!(expected.len(), 3);
    assert_eq!((some.columns, some.rows), (all.columns, expected));
}

#[test]
fn one_shot_reads_are_asked_once_per_namespace_and_joined() {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let api = super::test_support_free::api_over(Arc::new(backend));
    let c = ctx("staging-eu");
    let two = scope(&["payments", "checkout"]);
    let releases = |s: &NamespaceScope| match wait_ticket(api.releases(&c, s.clone())) {
        QueryResult::Value(s) => s,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
            panic!("expected releases, got {other:?}")
        }
    };
    let (some, mut all) = (releases(&two), releases(&NamespaceScope::All).value);
    all.rows.retain(|r| two.covers(&r.namespace));
    all.unreadable.retain(|r| two.covers(&r.namespace));
    assert_ne!(all.rows, []);
    assert_eq!((some.value, some.scope), (all, ResultScope::Complete));
    for kind in [GatewayKind::HttpRoute, GatewayKind::GatewayClass] {
        let routes = |s: &NamespaceScope| match wait_ticket(api.gateway_list(&c, kind, s.clone())) {
            QueryResult::Value(s) => s.value,
            other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                panic!("expected rows, got {other:?}")
            }
        };
        let (some, mut all) = (routes(&two), routes(&NamespaceScope::All));
        all.retain(|r| r.namespace.as_ref().is_none_or(|ns| two.covers(ns)));
        assert_ne!(all, []);
        assert_eq!(some, all);
    }
    let secrets = |s: &NamespaceScope| match wait_ticket(api.esync(&c, s.clone())) {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
            panic!("expected the External Secrets view, got {other:?}")
        }
    };
    let kubecortex_core::esync::EsyncState::Installed(some) = secrets(&two) else {
        panic!("expected a view");
    };
    let kubecortex_core::esync::EsyncState::Installed(all) = secrets(&NamespaceScope::All) else {
        panic!("expected a view");
    };
    // Cluster stores are in every namespace's read; they are listed once.
    assert_eq!(some.cluster_stores, all.cluster_stores);
}
