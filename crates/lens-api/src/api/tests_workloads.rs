//! Deployments, nodes and their actions through `Api`, over the fixture backend: the watches,
//! the confirmation gate for the Wave 3 actions, and the derived figures (rules A1, A2, A4, A5).
//!
//! Provenance for every expectation: derived from rules A1, A2, A4 and A5 in
//! docs/engineering-rules.md and from the Decisions section of docs/plans/wave-3.md; the data is the
//! fictional demo set, and the resource version "4821" is a made-up constant, not observed
//! cluster behaviour.
#![cfg(feature = "fixtures")]

use super::test_support::ctx;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, ProblemSources};
use crate::fixture_backend::{self, demo_deployments, demo_nodes};
use crate::{
    ActionBehavior, Confirmation, FIXTURE_RESOURCE_VERSION, FixtureBackend, Scenario, Step,
};
use lens_core::{
    Action, ActionOutcome, DryRun, EventReasonCount, Freshness, NamespaceScope, ObjectRef, PodRow,
    QueryResult, ResourceKind, ResultScope,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

const NODE: &str = "ip-10-4-2-57.example.internal";
const BLOCKED_POD: &str = "payments-gateway-66b4d7c8f-lm5sd";

fn pods() -> Vec<PodRow> {
    ["pod-a", "pod-b", BLOCKED_POD]
        .into_iter()
        .map(|name| {
            fixture_backend::pod(
                "payments",
                name,
                "Running",
                (1, 1),
                0,
                Some(NODE),
                Duration::from_hours(1),
            )
        })
        .collect()
}

fn api(behavior: ActionBehavior, blocked: Vec<String>) -> Api {
    api_slow_deployments_and_nodes(behavior, blocked, Duration::ZERO)
}

/// Like [`api`], but the deployments and nodes lists arrive `lag` after the pods list, as they
/// do when the three watches are scheduled apart under load.
fn api_slow_deployments_and_nodes(
    behavior: ActionBehavior,
    blocked: Vec<String>,
    lag: Duration,
) -> Api {
    let scenario = Scenario {
        pods: vec![Step::Rows(pods(), ResultScope::Complete), Step::Hang],
        deployments: vec![
            Step::Wait(lag),
            Step::Rows(demo_deployments(), ResultScope::Complete),
            Step::Hang,
        ],
        nodes: vec![
            Step::Wait(lag),
            Step::Rows(demo_nodes(), ResultScope::Complete),
            Step::Hang,
        ],
        drain_blocked: BTreeMap::from([(NODE.to_owned(), blocked)]),
        actions: behavior,
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(
        fixture_backend::context_info("staging-eu", "kubeconfig", true),
        scenario,
    )]);
    api_over(Arc::new(backend))
}

fn deployment_ref(name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Deployment,
        name: name.to_owned(),
    }
}

fn node_ref(name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: None,
        kind: ResourceKind::Node,
        name: name.to_owned(),
    }
}

fn typed(name: &str) -> Confirmation {
    Confirmation {
        typed_name: Some(name.to_owned()),
    }
}

#[test]
fn the_deployment_and_node_watches_deliver_the_demo_rows_live() {
    // derived: the demo set has 6 deployments and 4 nodes (docs/plans/wave-3.md, fixtures).
    let api = api(ActionBehavior::Accept, vec![]);
    let deployments = api.watch_deployments(&ctx("staging-eu"), NamespaceScope::All);
    let nodes = api.watch_nodes(&ctx("staging-eu"));
    wait_until(|| deployments.latest().is_some() && nodes.latest().is_some());
    let QueryResult::Value(d) = deployments.latest().unwrap().as_ref().clone() else {
        panic!("expected deployments");
    };
    let QueryResult::Value(n) = nodes.latest().unwrap().as_ref().clone() else {
        panic!("expected nodes");
    };
    assert_eq!(d.value.len(), 6);
    assert_eq!(n.value.len(), 4);
    assert_eq!(d.freshness, Freshness::Live);
    assert_eq!(n.freshness, Freshness::Live);
}

#[test]
fn a_deployment_scale_is_prepared_with_a_dry_run_then_done() {
    // derived: rule A4 (dry run shown first), rule A5 (the prepared version is the one sent).
    let api = api(ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(
        Action::ScaleDeployment { replicas: 5 },
        deployment_ref("payments-gateway"),
    ))
    .unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.resource_version(), FIXTURE_RESOURCE_VERSION);
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert_eq!(
        outcome,
        ActionOutcome::Done {
            summary: "deployment payments-gateway was scaled to 5 replicas".to_owned()
        }
    );
}

#[test]
fn scaling_beyond_what_kubernetes_can_hold_is_refused_before_any_call() {
    // derived: the API's replicas field is a 32-bit signed integer, so u32 values above
    // i32::MAX cannot be sent without wrapping to a wrong number (rule A8).
    let api = api(ActionBehavior::Accept, vec![]);
    let replicas = u32::try_from(i32::MAX).unwrap() + 1;
    let error = wait_ticket(api.prepare(
        Action::ScaleDeployment { replicas },
        deployment_ref("payments-gateway"),
    ))
    .unwrap_err();
    assert!(error.message.contains("replicas"), "{error}");
}

#[test]
fn a_node_action_on_a_pod_target_or_a_deployment_on_a_node_is_refused() {
    // derived: Action::target_kind says which kind each action applies to (rule A4).
    let api = api(ActionBehavior::Accept, vec![]);
    let error = wait_ticket(api.prepare(Action::CordonNode, deployment_ref("payments-gateway")))
        .unwrap_err();
    assert!(error.message.contains("Node"), "{error}");
    let error = wait_ticket(api.prepare(Action::RestartDeployment, node_ref(NODE))).unwrap_err();
    assert!(error.message.contains("Deployment"), "{error}");
}

#[test]
fn every_new_action_on_a_protected_context_needs_the_target_name() {
    // derived: rule A4: protected contexts need the typed name; the name is the target's.
    let api = api(ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("staging-eu"), true);
    let cases = [
        (
            Action::ScaleDeployment { replicas: 1 },
            deployment_ref("payments-gateway"),
        ),
        (
            Action::RestartDeployment,
            deployment_ref("payments-gateway"),
        ),
        (Action::CordonNode, node_ref(NODE)),
        (
            Action::UncordonNode,
            node_ref("ip-10-4-3-08.example.internal"),
        ),
        (Action::DrainNode, node_ref(NODE)),
    ];
    for (action, target) in cases {
        let name = target.name.clone();
        let plan = wait_ticket(api.prepare(action, target.clone())).unwrap();
        assert!(plan.needs_typed_name(), "{action:?}");
        let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
        assert!(
            matches!(outcome, ActionOutcome::Cancelled { .. }),
            "{outcome:?}"
        );
        let plan = wait_ticket(api.prepare(action, target)).unwrap();
        let outcome = wait_ticket(api.confirm(plan, typed(&name)));
        assert!(
            matches!(
                outcome,
                ActionOutcome::Done { .. } | ActionOutcome::Partial { .. }
            ),
            "{action:?}: {outcome:?}"
        );
    }
}

#[test]
fn a_backend_without_a_dry_run_blocks_every_new_action() {
    // derived: every new action supports a dry run (Action::supports_dry_run), so NotOffered
    // is refused (rule A4: fail closed).
    let api = api(
        ActionBehavior::NoDryRun("not offered here".to_owned()),
        vec![],
    );
    let cases = [
        (
            Action::ScaleDeployment { replicas: 1 },
            deployment_ref("payments-gateway"),
        ),
        (
            Action::RestartDeployment,
            deployment_ref("payments-gateway"),
        ),
        (Action::CordonNode, node_ref(NODE)),
        (
            Action::UncordonNode,
            node_ref("ip-10-4-3-08.example.internal"),
        ),
        (Action::DrainNode, node_ref(NODE)),
    ];
    for (action, target) in cases {
        let plan = wait_ticket(api.prepare(action, target)).unwrap();
        assert!(matches!(plan.dry_run(), DryRun::NotOffered { .. }));
        let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
        assert!(
            matches!(outcome, ActionOutcome::Cancelled { .. }),
            "{action:?}: {outcome:?}"
        );
    }
}

#[test]
fn switching_context_cancels_a_prepared_drain() {
    // derived: rule A5.
    let api = api(ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DrainNode, node_ref(NODE))).unwrap();
    api.cancel_pending(&ctx("staging-eu"));
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
}

#[test]
fn a_node_conflict_is_reported_not_retried() {
    // derived: rule A5.
    let api = api(ActionBehavior::Conflict, vec![]);
    let plan = wait_ticket(api.prepare(Action::CordonNode, node_ref(NODE))).unwrap();
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Conflict { .. }),
        "{outcome:?}"
    );
}

#[test]
fn a_drain_with_a_blocked_pod_is_partial_and_names_what_is_left() {
    // derived: three pods on the node, one blocked by a budget: 2 evicted, 1 remains.
    let api = api(ActionBehavior::Accept, vec![BLOCKED_POD.to_owned()]);
    let plan = wait_ticket(api.prepare(Action::DrainNode, node_ref(NODE))).unwrap();
    let DryRun::Accepted { summary } = plan.dry_run() else {
        panic!("expected an accepted dry run");
    };
    assert!(summary.contains("2 pods evicted"), "{summary}");
    assert!(summary.contains(BLOCKED_POD), "{summary}");
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    let ActionOutcome::Partial { done, remaining } = outcome else {
        panic!("expected Partial, got {outcome:?}");
    };
    assert!(done.contains("2 pods were evicted"), "{done}");
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].contains(BLOCKED_POD), "{remaining:?}");
}

#[test]
fn a_drain_summary_agrees_in_number_with_the_pods_it_counts() {
    // derived: plain English plural agreement (close-out item 5). The node has three pods;
    // blocking two leaves one evicted ("1 pod ... was"), blocking all three leaves none
    // ("0 pods ... were"); blocking one leaves two ("2 pods ... were", pinned above).
    let blocked = |n: usize| {
        ["pod-a", "pod-b", BLOCKED_POD]
            .into_iter()
            .take(n)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for (count, plan_words, done_words) in [
        (2, "1 pod evicted", "1 pod was evicted"),
        (3, "0 pods evicted", "0 pods were evicted"),
    ] {
        let api = api(ActionBehavior::Accept, blocked(count));
        let plan = wait_ticket(api.prepare(Action::DrainNode, node_ref(NODE))).unwrap();
        let DryRun::Accepted { summary } = plan.dry_run() else {
            panic!("expected an accepted dry run");
        };
        assert!(summary.contains(plan_words), "{summary}");
        let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
        let ActionOutcome::Partial { done, .. } = outcome else {
            panic!("expected Partial, got {outcome:?}");
        };
        assert!(done.contains(done_words), "{done}");
    }
}

#[test]
fn a_clean_drain_is_done() {
    // derived: three pods, none blocked: all three evicted.
    let api = api(ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DrainNode, node_ref(NODE))).unwrap();
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert_eq!(
        outcome,
        ActionOutcome::Done {
            summary: format!("node {NODE} was cordoned and 3 pods were evicted")
        }
    );
}

#[test]
fn problems_are_assembled_from_the_watches_and_carry_freshness() {
    // derived: the demo set has stalled deployments and a not-ready node, so there are
    // problems; every input is live, so the result is live (rule A2).
    let api =
        api_slow_deployments_and_nodes(ActionBehavior::Accept, vec![], Duration::from_millis(150));
    let context = ctx("staging-eu");
    let pods = api.watch_pods(&context, NamespaceScope::All);
    let deployments = api.watch_deployments(&context, NamespaceScope::All);
    let nodes = api.watch_nodes(&context);
    let sources = ProblemSources {
        pods: Some((&pods, &NamespaceScope::All)),
        deployments: Some((&deployments, &NamespaceScope::All)),
        nodes: Some(&nodes),
        events: None,
    };
    // `problems` answers as soon as any one list has arrived and names the rest as missing, so
    // `is_some` is not "all three arrived". Wait for the one gap this test expects (the events
    // watch it never opened): that means pods, deployments and nodes are all in.
    let only_events_missing = ResultScope::Partial {
        missing: vec!["events (not watched)".to_owned()],
    };
    let mut seen = None;
    wait_until(|| {
        seen = api.problems(&context, &sources);
        matches!(&seen, Some(QueryResult::Value(s)) if s.scope == only_events_missing)
    });
    let Some(QueryResult::Value(snapshot)) = seen else {
        panic!("expected problems, saw {seen:?}");
    };
    assert!(snapshot.value.len() > 1, "{:?}", snapshot.value);
    assert_eq!(snapshot.freshness, Freshness::Live);
    assert_eq!(
        snapshot.scope,
        ResultScope::Partial {
            missing: vec!["events (not watched)".to_owned()]
        }
    );
}

#[test]
fn pods_per_node_needs_an_all_namespaces_list() {
    // derived: three pods on one node; a one-namespace list cannot count a node (A1).
    let api = api(ActionBehavior::Accept, vec![]);
    let pods = api.watch_pods(&ctx("staging-eu"), NamespaceScope::All);
    wait_until(|| api.pods_per_node(&pods, &NamespaceScope::All).is_some());
    let QueryResult::Value(counts) = api.pods_per_node(&pods, &NamespaceScope::All).unwrap() else {
        panic!("expected counts");
    };
    assert_eq!(counts.value.get(NODE), Some(&3));
    assert!(matches!(
        api.pods_per_node(&pods, &NamespaceScope::One("payments".to_owned())),
        Some(QueryResult::Unsupported { .. })
    ));
}

fn demo_api() -> Api {
    api_over(Arc::new(FixtureBackend::demo_dropping_after(
        Duration::from_millis(30),
    )))
}

trait Fresh {
    fn freshness(&self) -> Option<Freshness>;
}

impl<T> Fresh for super::Watch<T> {
    fn freshness(&self) -> Option<Freshness> {
        freshness_of(self)
    }
}

fn freshness_of<T>(watch: &super::Watch<T>) -> Option<Freshness> {
    match watch.latest()?.as_ref() {
        QueryResult::Value(snapshot) => Some(snapshot.freshness),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

#[test]
fn a_dropped_deployments_watch_keeps_its_rows_marked_stale() {
    // derived: rule A2: after the connection drops the last rows stay, marked Stale.
    let api = demo_api();
    let context = ctx("staging-eu");
    let deployments = api.watch_deployments(&context, NamespaceScope::All);
    wait_until(|| matches!(freshness_of(&deployments), Some(Freshness::Stale { .. })));
    let QueryResult::Value(snapshot) = deployments.latest().unwrap().as_ref().clone() else {
        panic!("expected stale rows, not an error");
    };
    assert_eq!(snapshot.value.len(), 6);
}

#[test]
fn problems_from_dropped_watches_are_stale() {
    // derived: rule A2: a problem worked out from stale data is marked stale, even though the
    // problem list itself is still produced.
    let api = demo_api();
    let context = ctx("staging-eu");
    let pods = api.watch_pods(&context, NamespaceScope::All);
    let deployments = api.watch_deployments(&context, NamespaceScope::All);
    let nodes = api.watch_nodes(&context);
    let sources = ProblemSources {
        pods: Some((&pods, &NamespaceScope::All)),
        deployments: Some((&deployments, &NamespaceScope::All)),
        nodes: Some(&nodes),
        events: None,
    };
    // The three watches drop on their own timers. The problem list is `Stale` as soon as ONE of
    // them is, while the problems found from the others are still live, so the wait is for every
    // source to be stale, not for the list's freshness (which only means "at least one").
    wait_until(|| {
        [&pods as &dyn Fresh, &deployments, &nodes]
            .iter()
            .all(|w| matches!(w.freshness(), Some(Freshness::Stale { .. })))
    });
    let Some(QueryResult::Value(snapshot)) = api.problems(&context, &sources) else {
        panic!("expected problems");
    };
    assert!(matches!(snapshot.freshness, Freshness::Stale { .. }));
    assert!(snapshot.value.len() > 1, "{:?}", snapshot.value);
    assert!(
        snapshot
            .value
            .iter()
            .all(|p| matches!(p.freshness, Freshness::Stale { .. }))
    );
}

#[test]
fn forbidden_nodes_make_problems_partial_and_name_the_nodes() {
    // derived: rule A1: prod-payments scripts a forbidden nodes list and a partial deployments
    // list; problems must name both gaps rather than read as complete.
    let api = demo_api();
    let context = ctx("prod-payments");
    let pods = api.watch_pods(&context, NamespaceScope::All);
    let deployments = api.watch_deployments(&context, NamespaceScope::All);
    let nodes = api.watch_nodes(&context);
    let sources = ProblemSources {
        pods: Some((&pods, &NamespaceScope::All)),
        deployments: Some((&deployments, &NamespaceScope::All)),
        nodes: Some(&nodes),
        events: None,
    };
    // Wait for every source's first answer: problems() already returns a value (Partial,
    // "still connecting") once one list is in, which made this test racy.
    wait_until(|| {
        pods.latest().is_some() && deployments.latest().is_some() && nodes.latest().is_some()
    });
    let Some(QueryResult::Value(snapshot)) = api.problems(&context, &sources) else {
        panic!("expected problems");
    };
    let ResultScope::Partial { missing } = snapshot.scope else {
        panic!("expected Partial");
    };
    assert!(
        missing.iter().any(|m| m.starts_with("nodes: forbidden")),
        "{missing:?}"
    );
    assert!(
        missing.iter().any(|m| m.contains("billing-secure")),
        "{missing:?}"
    );
}

#[test]
fn a_one_namespace_pod_list_makes_problems_partial() {
    // derived: rule A1: a single-namespace list cannot show problems elsewhere.
    let api = api(ActionBehavior::Accept, vec![]);
    let context = ctx("staging-eu");
    let scope = NamespaceScope::One("payments".to_owned());
    let pods = api.watch_pods(&context, scope.clone());
    let nodes = api.watch_nodes(&context);
    let sources = ProblemSources {
        pods: Some((&pods, &scope)),
        deployments: None,
        nodes: Some(&nodes),
        events: None,
    };
    wait_until(|| api.problems(&context, &sources).is_some());
    let Some(QueryResult::Value(snapshot)) = api.problems(&context, &sources) else {
        panic!("expected problems");
    };
    let ResultScope::Partial { missing } = snapshot.scope else {
        panic!("expected Partial");
    };
    assert!(
        missing
            .iter()
            .any(|m| m == "pods: only namespace payments was listed"),
        "{missing:?}"
    );
}

#[test]
fn an_expired_sign_in_is_an_error_on_both_new_watches() {
    // derived: rule A1: edge-lab scripts AuthExpired; it is a typed error, not an empty list.
    let api = demo_api();
    let context = ctx("edge-lab");
    let deployments = api.watch_deployments(&context, NamespaceScope::All);
    let nodes = api.watch_nodes(&context);
    wait_until(|| deployments.latest().is_some() && nodes.latest().is_some());
    for latest in [deployments.latest().map(|l| matches!(l.as_ref(), QueryResult::Error(e) if e.kind == lens_core::QueryErrorKind::AuthExpired)),
                   nodes.latest().map(|l| matches!(l.as_ref(), QueryResult::Error(e) if e.kind == lens_core::QueryErrorKind::AuthExpired))] {
        assert_eq!(latest, Some(true));
    }
}

#[test]
fn event_reasons_count_warnings_by_occurrences_through_the_api() {
    // derived from the demo events (demo_detail.rs): Warning BackOff x212, FailedScheduling x9,
    // Failed x6, one event each; the Normal events (Pulled, ScalingReplicaSet) are excluded when
    // warnings_only. Order: most occurrences first.
    let api = demo_api();
    let events = api.watch_events(&ctx("staging-eu"), NamespaceScope::All, None);
    wait_until(|| events.latest().is_some());
    let Some(QueryResult::Value(snapshot)) = api.event_reasons(&events, true) else {
        panic!("expected reasons");
    };
    let got: Vec<(&str, u32)> = snapshot
        .value
        .iter()
        .map(|r: &EventReasonCount| (r.reason.as_str(), r.occurrences))
        .collect();
    assert_eq!(
        got,
        [("BackOff", 212), ("FailedScheduling", 9), ("Failed", 6)]
    );
}
