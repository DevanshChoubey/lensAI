//! The pure assembly of problems from watch results. Expectations are derived by hand from the
//! rules in `derived.rs` and rule A1/A2 (a missing input is named, never silently empty; the
//! result is as stale as its stalest input). Fictional data.

use super::{Input, Inputs, assemble_problems};
use kubecortex_core::{
    ContextId, Freshness, NodeRow, PodPhase, PodRow, QueryError, QueryErrorKind, QueryResult,
    ReadyCount, ResultScope, Snapshot, Target,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn crashing_pod() -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
        phase: PodPhase::Running,
        status: "CrashLoopBackOff".to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 17,
        node: Some("ip-10-4-2-57.example.internal".to_owned()),
        created: Some(now() - Duration::from_hours(2)),
    }
}

fn value<T>(rows: Vec<T>, freshness: Freshness) -> QueryResult<Vec<T>> {
    QueryResult::Value(Snapshot {
        value: rows,
        freshness,
        scope: ResultScope::Complete,
    })
}

fn forbidden<T>() -> QueryResult<Vec<T>> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ctx(),
            namespace: None,
            kind: "Node".to_owned(),
            name: None,
        },
        message: "nodes is forbidden".to_owned(),
    })
}

#[test]
fn every_input_connecting_gives_nothing_yet() {
    // derived: rule A1: no first result means no answer, not an empty list of problems.
    let inputs = Inputs {
        pods: Input::Connecting,
        deployments: Input::Connecting,
        nodes: Input::Connecting,
        events: Input::NotWatched,
        narrowed: Vec::new(),
    };
    assert!(assemble_problems(&ctx(), now(), &inputs).is_none());
}

#[test]
fn nothing_readable_is_unsupported_and_names_each_gap() {
    // derived: rule A1: with no list readable the screen must say so, not show "no problems".
    let nodes = forbidden::<NodeRow>();
    let inputs = Inputs {
        pods: Input::NotWatched,
        deployments: Input::NotWatched,
        nodes: Input::Result(&nodes),
        events: Input::NotWatched,
        narrowed: Vec::new(),
    };
    let Some(QueryResult::Unsupported { reason }) = assemble_problems(&ctx(), now(), &inputs)
    else {
        panic!("expected Unsupported");
    };
    assert!(reason.contains("pods (not watched)"), "{reason}");
    assert!(reason.contains("nodes: forbidden"), "{reason}");
}

#[test]
fn a_missing_input_makes_the_result_partial_and_names_it() {
    // derived: one pod in CrashLoopBackOff is one Failing problem (kubectl status word); the
    // unwatched lists are listed as missing, sorted.
    let pods = value(vec![crashing_pod()], Freshness::Live);
    let inputs = Inputs {
        pods: Input::Result(&pods),
        deployments: Input::NotWatched,
        nodes: Input::NotWatched,
        events: Input::NotWatched,
        narrowed: Vec::new(),
    };
    let Some(QueryResult::Value(snapshot)) = assemble_problems(&ctx(), now(), &inputs) else {
        panic!("expected a value");
    };
    assert_eq!(snapshot.value.len(), 1);
    assert_eq!(snapshot.freshness, Freshness::Live);
    assert_eq!(
        snapshot.scope,
        ResultScope::Partial {
            missing: vec![
                "deployments (not watched)".to_owned(),
                "events (not watched)".to_owned(),
                "nodes (not watched)".to_owned(),
            ]
        }
    );
}

#[test]
fn stale_pods_make_every_problem_stale() {
    // derived: rule A2: a problem worked out from a dropped watch is not shown as current. The
    // result takes the stalest input's freshness even when another input is live.
    let since = now() - Duration::from_mins(3);
    let pods = value(vec![crashing_pod()], Freshness::Stale { since });
    let nodes = value(Vec::<NodeRow>::new(), Freshness::Live);
    let inputs = Inputs {
        pods: Input::Result(&pods),
        deployments: Input::NotWatched,
        nodes: Input::Result(&nodes),
        events: Input::NotWatched,
        narrowed: Vec::new(),
    };
    let Some(QueryResult::Value(snapshot)) = assemble_problems(&ctx(), now(), &inputs) else {
        panic!("expected a value");
    };
    assert_eq!(snapshot.freshness, Freshness::Stale { since });
    assert_eq!(snapshot.value.len(), 1);
    assert_eq!(snapshot.value[0].freshness, Freshness::Stale { since });
}

#[test]
fn a_single_namespace_list_makes_the_result_partial() {
    // derived: rule A1: problems in other namespaces cannot be seen from a one-namespace list,
    // so the result must say so rather than read as complete.
    let pods = value(vec![crashing_pod()], Freshness::Live);
    let nodes = value(Vec::<NodeRow>::new(), Freshness::Live);
    let inputs = Inputs {
        pods: Input::Result(&pods),
        deployments: Input::NotWatched,
        nodes: Input::Result(&nodes),
        events: Input::NotWatched,
        narrowed: vec!["pods: only namespace payments was listed".to_owned()],
    };
    let Some(QueryResult::Value(snapshot)) = assemble_problems(&ctx(), now(), &inputs) else {
        panic!("expected a value");
    };
    let ResultScope::Partial { missing } = snapshot.scope else {
        panic!("expected Partial");
    };
    assert!(missing.contains(&"pods: only namespace payments was listed".to_owned()));
}
