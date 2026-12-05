//! Problem computation. Every expectation is derived by hand in the test (rule A6) from the
//! rules written in `problems/mod.rs` and the Kubernetes status words kubectl prints; none is
//! copied from the engine's output. The cluster data is fictional (rule E7).

use super::*;
use crate::{
    DeploymentCondition, DeploymentStrategy, NodeCondition, NodeTaint, ReadyCount, RolloutState,
    TaintEffect,
};
use std::time::UNIX_EPOCH;

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn ago(minutes: u64) -> SystemTime {
    now() - Duration::from_mins(minutes)
}

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn pod(name: &str, phase: PodPhase, status: &str, node: Option<&str>, age_min: u64) -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        phase,
        status: status.to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 17,
        node: node.map(str::to_owned),
        created: Some(ago(age_min)),
    }
}

fn scheduling_event(pod: &str, message: &str, first: u64, last: u64) -> EventRow {
    EventRow {
        namespace: "payments".to_owned(),
        involved: ("Pod".to_owned(), pod.to_owned()),
        event_type: EventType::Warning,
        reason: "FailedScheduling".to_owned(),
        message: message.to_owned(),
        count: 9,
        first_seen: Some(ago(first)),
        last_seen: Some(ago(last)),
    }
}

fn cond(
    kind: &str,
    status: ConditionStatus,
    reason: &str,
    message: &str,
    at: u64,
) -> DeploymentCondition {
    DeploymentCondition {
        kind: kind.to_owned(),
        status,
        reason: reason.to_owned(),
        message: message.to_owned(),
        last_transition: Some(ago(at)),
    }
}

fn deployment(
    name: &str,
    rollout: RolloutState,
    conditions: Vec<DeploymentCondition>,
) -> DeploymentRow {
    DeploymentRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        desired: 3,
        ready: 1,
        updated: 2,
        available: 1,
        rollout,
        paused: false,
        strategy: DeploymentStrategy::Recreate,
        images: vec!["registry.example.com/x:1".to_owned()],
        conditions,
        created: None,
    }
}

fn node(
    name: &str,
    ready: NodeReady,
    pressures: Vec<NodePressure>,
    conditions: Vec<NodeCondition>,
) -> NodeRow {
    NodeRow {
        name: name.to_owned(),
        ready,
        roles: vec![],
        unschedulable: false,
        kubelet_version: Some("v1.34.2".to_owned()),
        internal_ip: Some("10.4.1.90".to_owned()),
        zone: None,
        allocatable_pods: Some(58),
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: vec![NodeTaint {
            key: "k".to_owned(),
            value: String::new(),
            effect: TaintEffect::NoSchedule,
        }],
        pressures,
        conditions,
        created: None,
    }
}

fn node_cond(
    kind: &str,
    status: ConditionStatus,
    reason: &str,
    message: &str,
    at: u64,
) -> NodeCondition {
    NodeCondition {
        kind: kind.to_owned(),
        status,
        reason: reason.to_owned(),
        message: message.to_owned(),
        last_transition: Some(ago(at)),
    }
}

const LIVE: Freshness = Freshness::Live;

fn run(
    context: &ContextId,
    pods: &[PodRow],
    pods_f: Freshness,
    events: Option<(&[EventRow], Freshness)>,
) -> Vec<Problem> {
    find_problems(&ProblemInputs {
        context,
        pods: Some(Evidence {
            rows: pods,
            freshness: pods_f,
        }),
        deployments: None,
        nodes: None,
        events: events.map(|(rows, freshness)| Evidence { rows, freshness }),
        now: now(),
        pending_grace: Duration::from_mins(5),
    })
}

#[test]
fn crash_loops_and_image_pulls_are_failing_with_the_status_word() {
    // derived: kubectl prints CrashLoopBackOff / ImagePullBackOff / ErrImagePull as STATUS, and
    // `Init:` in front for init containers. Rule: those words are Failing; summary text is the
    // literal template in `pod_problem`.
    let ctx = ctx();
    let pods = [
        pod("a", PodPhase::Running, "CrashLoopBackOff", Some("n1"), 52),
        pod(
            "b",
            PodPhase::Pending,
            "Init:ImagePullBackOff",
            Some("n1"),
            8,
        ),
        pod("c", PodPhase::Pending, "ErrImagePull", Some("n1"), 8),
        pod("d", PodPhase::Running, "Running", Some("n1"), 52),
        pod("e", PodPhase::Pending, "ContainerCreating", Some("n1"), 80),
    ];
    let out = run(&ctx, &pods, LIVE, None);
    let got: Vec<(&str, &ProblemKind, &str)> = out
        .iter()
        .map(|p| (p.object.name.as_str(), &p.kind, p.summary.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "a",
                &ProblemKind::CrashLoop,
                "Container keeps crashing (status CrashLoopBackOff, 17 restarts)"
            ),
            (
                "b",
                &ProblemKind::ImagePull,
                "Image cannot be pulled (status Init:ImagePullBackOff)"
            ),
            (
                "c",
                &ProblemKind::ImagePull,
                "Image cannot be pulled (status ErrImagePull)"
            ),
        ]
    );
    assert!(
        out.iter()
            .all(|p| p.severity == Severity::Failing && p.since.is_none())
    );
    assert_eq!(out[0].object.kind, ResourceKind::Pod);
    assert_eq!(out[0].object.namespace.as_deref(), Some("payments"));
    assert_eq!(out[0].object.context, ctx);
}

#[test]
fn an_unscheduled_pod_uses_the_schedulers_own_message_and_earliest_time() {
    // derived: the pod is Pending with no node. Events: two FailedScheduling, first seen 13 and
    // 6 min ago, last seen 2 and 1 min ago. The reason is the message of the one seen last (1
    // min ago); since is the earliest of the event first-seen times and the pod's creation (14
    // min ago) = 14 min ago. Stuck, not Failing.
    let pods = [pod("fraud-score-1", PodPhase::Pending, "Pending", None, 14)];
    let events = [
        scheduling_event("fraud-score-1", "old message", 13, 2),
        scheduling_event(
            "fraud-score-1",
            "0/4 nodes are available: 2 Insufficient memory.",
            6,
            1,
        ),
        scheduling_event("other-pod", "not mine", 14, 0),
    ];
    let out = run(&ctx(), &pods, LIVE, Some((&events, LIVE)));
    assert_eq!(out.len(), 1);
    let p = &out[0];
    assert_eq!(
        p.kind,
        ProblemKind::Pending {
            reason: Some("0/4 nodes are available: 2 Insufficient memory.".to_owned())
        }
    );
    assert_eq!(p.severity, Severity::Stuck);
    assert_eq!(p.since, Some(ago(14)));
    assert_eq!(
        p.summary,
        "Not scheduled: 0/4 nodes are available: 2 Insufficient memory."
    );
}

#[test]
fn a_fresh_unscheduled_pod_is_not_a_problem_until_the_grace_or_an_event() {
    // derived from the stated rule: unscheduled and younger than 5 min with no event is normal
    // scheduling; at exactly 5 min it counts; with a FailedScheduling event it counts at once.
    let young = [pod("p", PodPhase::Pending, "Pending", None, 1)];
    assert_eq!(run(&ctx(), &young, LIVE, None).len(), 0);
    let edge = [pod("p", PodPhase::Pending, "Pending", None, 5)];
    let out = run(&ctx(), &edge, LIVE, None);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].kind, ProblemKind::Pending { reason: None });
    assert_eq!(
        out[0].summary,
        "Not scheduled; the scheduler's reason is no longer available"
    );
    assert_eq!(out[0].since, Some(ago(5)));
    let events = [scheduling_event("p", "no nodes", 1, 1)];
    assert_eq!(run(&ctx(), &young, LIVE, Some((&events, LIVE))).len(), 1);
    // A pod already on a node is not "not scheduled", whatever its age.
    let placed = [pod(
        "p",
        PodPhase::Pending,
        "ContainerCreating",
        Some("n"),
        60,
    )];
    assert_eq!(run(&ctx(), &placed, LIVE, Some((&events, LIVE))).len(), 0);
}

#[test]
fn a_problem_is_as_stale_as_the_inputs_it_used() {
    // derived from rule A2: pods stale since 3 min ago, events live. The crash-loop used only
    // pods, so it is stale; the pending problem used pods and events, so it is stale too. With
    // live pods and stale events, a crash-loop stays live and the pending problem turns stale.
    let stale = Freshness::Stale { since: ago(3) };
    let pods = [
        pod("a", PodPhase::Running, "CrashLoopBackOff", Some("n"), 52),
        pod("b", PodPhase::Pending, "Pending", None, 14),
    ];
    let events = [scheduling_event("b", "no nodes", 10, 1)];
    let out = run(&ctx(), &pods, stale, Some((&events, LIVE)));
    assert!(out.iter().all(|p| p.freshness == stale));
    let out = run(&ctx(), &pods, LIVE, Some((&events, stale)));
    let by_name = |n: &str| out.iter().find(|p| p.object.name == n).map(|p| p.freshness);
    assert_eq!(by_name("a"), Some(LIVE));
    assert_eq!(by_name("b"), Some(stale));
    // An event about another pod does not make this pod's problem stale.
    let unrelated = [scheduling_event("zzz", "x", 10, 1)];
    let out = run(&ctx(), &pods, LIVE, Some((&unrelated, stale)));
    assert!(
        out.iter()
            .find(|p| p.object.name == "b")
            .is_some_and(|p| p.freshness == LIVE)
    );
}

type Shown = (String, ProblemKind, Option<SystemTime>, String);

fn shown(problems: &[Problem]) -> Vec<Shown> {
    problems
        .iter()
        .map(|p| {
            (
                p.object.name.clone(),
                p.kind.clone(),
                p.since,
                p.summary.clone(),
            )
        })
        .collect()
}

fn row(name: &str, kind: ProblemKind, since: SystemTime, summary: &str) -> Shown {
    (name.to_owned(), kind, Some(since), summary.to_owned())
}

fn deployment_problems_of(rows: &[DeploymentRow]) -> Vec<Problem> {
    find_problems(&ProblemInputs {
        context: &ctx(),
        pods: None,
        deployments: Some(Evidence {
            rows,
            freshness: LIVE,
        }),
        nodes: None,
        events: None,
        now: now(),
        pending_grace: PENDING_GRACE,
    })
}

fn node_problems_of(rows: &[NodeRow]) -> Vec<Problem> {
    find_problems(&ProblemInputs {
        context: &ctx(),
        pods: None,
        deployments: None,
        nodes: Some(Evidence {
            rows,
            freshness: LIVE,
        }),
        events: None,
        now: now(),
        pending_grace: PENDING_GRACE,
    })
}

#[test]
fn a_stalled_rollout_is_stuck_and_unavailable_replicas_are_failing() {
    // derived from the Deployment condition rules in `RolloutState`: Stalled is Stuck (since =
    // the Progressing transition, 7 min ago); Available=False is Failing with the counts "1 of
    // 3" (since = its transition, 8 min ago). Failing sorts before Stuck.
    let stalled = deployment(
        "ledger-sync-api",
        RolloutState::Stalled,
        vec![
            cond(
                "Available",
                ConditionStatus::False,
                "MinimumReplicasUnavailable",
                "",
                8,
            ),
            cond(
                "Progressing",
                ConditionStatus::False,
                "ProgressDeadlineExceeded",
                "ReplicaSet \"x\" has timed out progressing.",
                7,
            ),
        ],
    );
    let healthy = deployment(
        "ok",
        RolloutState::Complete,
        vec![cond(
            "Available",
            ConditionStatus::True,
            "MinimumReplicasAvailable",
            "",
            90,
        )],
    );
    let out = deployment_problems_of(&[healthy, stalled]);
    assert_eq!(
        shown(&out),
        [
            row(
                "ledger-sync-api",
                ProblemKind::Unavailable,
                ago(8),
                "1 of 3 replicas available"
            ),
            row(
                "ledger-sync-api",
                ProblemKind::RolloutStuck,
                ago(7),
                "Rollout exceeded its progress deadline: ReplicaSet \"x\" has timed out progressing."
            ),
        ]
    );
    assert_eq!(out[0].object.kind, ResourceKind::Deployment);
    assert_eq!(out[0].object.namespace.as_deref(), Some("payments"));
}

#[test]
fn a_replica_failure_is_failing_with_the_conditions_words() {
    // derived: ReplicaFailure=True (reason FailedCreate, message "exceeded quota") is Failing,
    // since its transition 4 min ago, summary "Pods cannot be created (reason): message".
    let failing = deployment(
        "quota-bound",
        RolloutState::ReplicaFailure {
            reason: "FailedCreate".to_owned(),
        },
        vec![cond(
            "ReplicaFailure",
            ConditionStatus::True,
            "FailedCreate",
            "exceeded quota",
            4,
        )],
    );
    assert_eq!(
        shown(&deployment_problems_of(&[failing])),
        [row(
            "quota-bound",
            ProblemKind::ReplicaFailure {
                reason: "FailedCreate".to_owned()
            },
            ago(4),
            "Pods cannot be created (FailedCreate): exceeded quota"
        )]
    );
}

#[test]
fn not_ready_and_unreachable_nodes_are_failing_with_the_conditions_words() {
    // derived: Ready=False is NodeNotReady, Ready=Unknown is NodeUnreachable; both Failing,
    // since the Ready transition; summary built from the condition's reason and message. A
    // ready node with no pressure is not a problem. Cluster-scoped: no namespace.
    let down = node(
        "n-down",
        NodeReady::NotReady,
        vec![],
        vec![node_cond(
            "Ready",
            ConditionStatus::False,
            "KubeletNotReady",
            "container runtime is down",
            2,
        )],
    );
    let lost = node(
        "n-lost",
        NodeReady::Unknown,
        vec![],
        vec![node_cond(
            "Ready",
            ConditionStatus::Unknown,
            "NodeStatusUnknown",
            "Kubelet stopped posting node status.",
            9,
        )],
    );
    let fine = node("n-fine", NodeReady::Ready, vec![], vec![]);
    let out = node_problems_of(&[fine, lost, down]);
    assert_eq!(
        shown(&out),
        [
            row(
                "n-down",
                ProblemKind::NodeNotReady,
                ago(2),
                "NotReady: KubeletNotReady: container runtime is down"
            ),
            row(
                "n-lost",
                ProblemKind::NodeUnreachable,
                ago(9),
                "Status unknown; the control plane lost contact with the kubelet: NodeStatusUnknown: Kubelet stopped posting node status."
            ),
        ]
    );
    assert!(
        out.iter()
            .all(|p| p.object.namespace.is_none() && p.object.kind == ResourceKind::Node)
    );
}

#[test]
fn node_pressure_is_stuck_and_sorts_after_failing() {
    // derived: a True DiskPressure is Stuck, since its transition 30 min ago; it lists after a
    // Failing NotReady node even though its name sorts first.
    let tight = node(
        "a-tight",
        NodeReady::Ready,
        vec![NodePressure::Disk],
        vec![node_cond(
            "DiskPressure",
            ConditionStatus::True,
            "KubeletHasDiskPressure",
            "low on disk",
            30,
        )],
    );
    let down = node("z-down", NodeReady::NotReady, vec![], vec![]);
    let out = node_problems_of(&[tight, down]);
    assert_eq!(
        shown(&out),
        [
            (
                "z-down".to_owned(),
                ProblemKind::NodeNotReady,
                None,
                "NotReady".to_owned()
            ),
            row(
                "a-tight",
                ProblemKind::NodePressure {
                    pressure: NodePressure::Disk
                },
                ago(30),
                "DiskPressure is True: KubeletHasDiskPressure: low on disk"
            ),
        ]
    );
}

#[test]
fn severity_is_a_function_of_the_kind_and_sorts_worst_first() {
    // derived: Failing < Stuck in the enum order, so ascending order is worst first.
    assert!(Severity::Failing < Severity::Stuck);
    for kind in [
        ProblemKind::CrashLoop,
        ProblemKind::ImagePull,
        ProblemKind::NodeNotReady,
        ProblemKind::NodeUnreachable,
        ProblemKind::Unavailable,
        ProblemKind::ReplicaFailure {
            reason: String::new(),
        },
    ] {
        assert_eq!(kind.severity(), Severity::Failing, "{kind:?}");
    }
    for kind in [
        ProblemKind::Pending { reason: None },
        ProblemKind::RolloutStuck,
        ProblemKind::NodePressure {
            pressure: NodePressure::Pid,
        },
    ] {
        assert_eq!(kind.severity(), Severity::Stuck, "{kind:?}");
    }
}

#[test]
fn output_does_not_depend_on_input_order() {
    // derived from rule A7: same rows in a different order give the same list.
    let a = pod("a", PodPhase::Running, "CrashLoopBackOff", Some("n"), 5);
    let b = pod("b", PodPhase::Running, "CrashLoopBackOff", Some("n"), 5);
    let c = ctx();
    let one = run(&c, &[a.clone(), b.clone()], LIVE, None);
    let two = run(&c, &[b, a], LIVE, None);
    assert_eq!(one, two);
}
