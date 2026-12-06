//! Each demo context reaches its intended state through the real `Api`.
//!
//! Provenance for every expectation: derived from the scenario definitions in `demo.rs` and rules
//! A1 (typed results, partial says what is missing) and A2 (a dropped watch is stale, with the
//! drop time). These tests do not claim to be observed cluster behaviour.

use super::*;
use crate::{Api, Watch};
use kubecortex_core::{Cell, Clock, Freshness, NamespaceScope, PodRow, QueryResult, ResourceKind};
use std::sync::Arc;
use std::time::Instant;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn api(backend: FixtureBackend) -> Api {
    Api::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {})).unwrap()
}

fn id(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// Waits for the watch's latest result to satisfy `ok`, and returns it. The two-second deadline
/// only bounds the test (rule E4).
fn wait_for<T>(
    w: &Watch<T>,
    ok: impl Fn(&QueryResult<Vec<T>>) -> bool,
) -> Arc<QueryResult<Vec<T>>> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(r) = w.latest()
            && ok(&r)
        {
            return r;
        }
        assert!(Instant::now() < deadline, "state not reached in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn is_value<T>(r: &QueryResult<Vec<T>>) -> bool {
    matches!(r, QueryResult::Value(_))
}

#[test]
fn the_demo_lists_the_four_mock_contexts_with_one_current() {
    let api = api(FixtureBackend::demo());
    let mut t = api.list_contexts();
    let deadline = Instant::now() + Duration::from_secs(2);
    let contexts = loop {
        match t.poll() {
            crate::TicketPoll::Ready(r) => break r.unwrap(),
            crate::TicketPoll::Pending => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            crate::TicketPoll::Lost => panic!("lost"),
        }
    };
    let names: Vec<&str> = contexts.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        names,
        ["kind-dev", "staging-eu", "prod-payments", "edge-lab"]
    );
    assert_eq!(contexts.iter().filter(|c| c.is_current).count(), 1);
}

#[test]
fn kind_dev_is_live_and_complete() {
    let api = api(FixtureBackend::demo());
    let w = api.watch_pods(&id("kind-dev"), NamespaceScope::All);
    let r = wait_for(&w, is_value);
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(s.freshness, Freshness::Live);
    assert_eq!(s.scope, ResultScope::Complete);
    assert_eq!(s.value.len(), 6);
}

#[test]
fn staging_eu_shows_failing_pods_live_then_goes_stale_at_the_clock_time() {
    // Zero pause: the script is Rows, Wait(0), Dropped, so the end state is stale; the failing
    // rows stay visible, marked stale from the clock's time (rule A2).
    let api = api(FixtureBackend::demo_dropping_after(Duration::ZERO));
    let w = api.watch_pods(&id("staging-eu"), NamespaceScope::All);
    let r = wait_for(
        &w,
        |r| matches!(r, QueryResult::Value(s) if !s.freshness.is_live()),
    );
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(
        s.freshness,
        Freshness::Stale {
            since: fixture_epoch()
        }
    );
    let statuses: Vec<&str> = s.value.iter().map(|p| p.status.as_str()).collect();
    for want in ["CrashLoopBackOff", "ImagePullBackOff", "Pending"] {
        assert!(statuses.contains(&want), "missing {want}");
    }
}

#[test]
fn staging_eu_stays_live_until_its_scripted_drop() {
    let api = api(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    let w = api.watch_pods(&id("staging-eu"), NamespaceScope::All);
    let r = wait_for(&w, is_value);
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(s.freshness, Freshness::Live);
}

#[test]
fn prod_payments_pods_are_partial_and_name_what_is_missing() {
    let api = api(FixtureBackend::demo());
    let w = api.watch_pods(&id("prod-payments"), NamespaceScope::All);
    let r = wait_for(&w, is_value);
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(
        s.scope,
        ResultScope::Partial {
            missing: vec!["namespace billing-secure (forbidden)".to_owned()]
        }
    );
    assert!(s.value.iter().all(|p| p.namespace != "billing-secure"));
}

#[test]
fn prod_payments_namespaces_are_complete() {
    let api = api(FixtureBackend::demo());
    let w = api.watch_namespaces(&id("prod-payments"));
    let r = wait_for(&w, is_value);
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(s.scope, ResultScope::Complete);
    assert!(s.value.iter().any(|n| n.name == "billing-secure"));
}

#[test]
fn edge_lab_fails_with_expired_sign_in_for_both_watches() {
    let api = api(FixtureBackend::demo());
    let pods = api.watch_pods(&id("edge-lab"), NamespaceScope::All);
    let nss = api.watch_namespaces(&id("edge-lab"));
    let r = wait_for(&pods, |_| true);
    let QueryResult::Error(e) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(e.kind, QueryErrorKind::AuthExpired);
    assert_eq!(e.target.context, id("edge-lab"));
    let r = wait_for(&nss, |_| true);
    let QueryResult::Error(e) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(e.kind, QueryErrorKind::AuthExpired);
}

#[test]
fn an_unknown_context_is_a_bad_kubeconfig_error() {
    let api = api(FixtureBackend::demo());
    let w = api.watch_pods(&id("nope"), NamespaceScope::One("x".into()));
    let r = wait_for(&w, |_| true);
    let QueryResult::Error(e) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(e.kind, QueryErrorKind::BadKubeconfig);
    assert_eq!(e.target.namespace.as_deref(), Some("x"));
}

#[test]
fn a_namespace_scope_keeps_only_that_namespaces_pods() {
    let api = api(FixtureBackend::demo());
    let w = api.watch_pods(&id("staging-eu"), NamespaceScope::One("payments".into()));
    let r = wait_for(&w, is_value);
    let QueryResult::Value(s) = r.as_ref() else {
        panic!("{r:?}")
    };
    assert_eq!(s.value.len(), 5);
    assert!(s.value.iter().all(|p| p.namespace == "payments"));
}

#[test]
fn custom_scenarios_replay_unsupported_and_wait_steps() {
    let info = context_info("lab", "~/.kube/config", true);
    let scenario = Scenario {
        namespaces: vec![Step::Unsupported("no namespaces here".into())],
        pods: vec![
            Step::Wait(Duration::from_millis(5)),
            Step::Rows(vec![], ResultScope::Complete),
            Step::Hang,
            Step::Failed(QueryErrorKind::Other, "never reached".into()),
        ],
        ..Scenario::default()
    };
    let api = api(FixtureBackend::new(vec![(info, scenario)]));
    let ns = api.watch_namespaces(&id("lab"));
    let r = wait_for(&ns, |_| true);
    assert!(
        matches!(r.as_ref(), QueryResult::Unsupported { reason } if reason == "no namespaces here")
    );
    let pods = api.watch_pods(&id("lab"), NamespaceScope::All);
    let r = wait_for(&pods, is_value);
    assert!(
        matches!(r.as_ref(), QueryResult::Value(s) if s.value.is_empty() && s.freshness.is_live())
    );
}

#[test]
fn a_watch_waits_at_a_gate_until_the_test_opens_it() {
    // derived: `Step::Until` is the latch of the second list. Nothing after it may arrive while
    // it is closed (checked over a pause long enough for a missing gate to show), and the rows
    // arrive once it is open.
    let info = context_info("lab", "~/.kube/config", true);
    let gate = Gate::new();
    let scenario = Scenario {
        pods: vec![
            Step::Until(gate.clone()),
            Step::Rows(vec![], ResultScope::Complete),
            Step::Hang,
        ],
        ..Scenario::default()
    };
    let api = api(FixtureBackend::new(vec![(info, scenario)]));
    let pods = api.watch_pods(&id("lab"), NamespaceScope::All);
    std::thread::sleep(Duration::from_millis(150));
    assert!(pods.latest().is_none(), "the gate was closed");
    gate.open();
    let r = wait_for(&pods, is_value);
    assert!(matches!(r.as_ref(), QueryResult::Value(s) if s.value.is_empty()));
    assert_eq!(gate, gate.clone());
    assert_ne!(gate, Gate::new());
}

/// `(ready, all)` of the pods of `app` in `namespace`: the ones named after it.
fn pods_named(pods: &[PodRow], namespace: &str, app: &str) -> (u32, u32) {
    let of = format!("{app}-");
    let mine = pods
        .iter()
        .filter(|p| p.namespace == namespace && p.name.starts_with(&of));
    mine.fold((0, 0), |(ready, all), p| {
        (ready + u32::from(p.ready.ready == p.ready.total), all + 1)
    })
}

// derived: a workload's row, its pane, the Scaling screen and the pod list speak of one cluster.
#[test]
fn the_demos_workloads_have_the_pods_their_rows_count() {
    let scenario = demo::contexts(Duration::from_secs(1))
        .into_iter()
        .find(|(info, _)| info.id == id("staging-eu"))
        .map(|(_, scenario)| scenario)
        .unwrap();
    let Some(Step::Rows(pods, _)) = scenario.pods.first() else {
        panic!("no pods");
    };
    let Some(Step::Rows(deployments, _)) = scenario.deployments.first() else {
        panic!("no deployments");
    };
    for d in deployments {
        let found = pods_named(pods, &d.namespace, &d.name);
        assert_eq!(found, (d.ready, d.desired), "{}", d.name);
    }
    for kind in [ResourceKind::StatefulSet, ResourceKind::DaemonSet] {
        let Some(Step::Rows(rows, _)) = scenario.kinds[&kind].first() else {
            panic!("no {kind}");
        };
        for row in rows {
            let count = row.cells.iter().find_map(|cell| {
                if let Cell::Count { have, want, .. } = cell {
                    Some((*have, *want))
                } else {
                    None
                }
            });
            let found = pods_named(pods, row.namespace.as_deref().unwrap(), &row.name);
            assert_eq!(Some(found), count, "{}", row.name);
        }
    }
    for w in &scenario.scaling.inputs.as_ref().unwrap().workloads {
        // The Scaling mock has two workloads of its own, which no list has.
        if ["payments-gateway", "fraud-score"].contains(&w.workload.name.as_str()) {
            let found = pods_named(pods, &w.workload.namespace, &w.workload.name);
            assert_eq!(found, (w.ready_replicas, w.status_replicas));
        }
    }
}
