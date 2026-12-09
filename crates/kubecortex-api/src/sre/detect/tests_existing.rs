//! The six detectors that wrap `kubecortex_core::problems::find_problems` (rule C5). What counts
//! as a crash loop, image pull, pending pod, node problem or stuck rollout keeps the provenance of
//! `problems/tests.rs` in core; here the expected values are the **hold times** (P: 60 s, 5 min,
//! 2 min, 15 min incident delay of `docs/plans/wave-8.md`), derived by hand.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::testkit::{ago, blank, read};
use super::{Outcome, detect_all};
use crate::sre::Thresholds;
use kubecortex_core::sre::{DetectorKind as D, FindingState};
use kubecortex_core::{
    ConditionStatus, DeploymentCondition, DeploymentRow, DeploymentStrategy, NodeCondition,
    NodePressure, NodeReady, NodeRow, PodPhase, PodRow, ReadyCount, RolloutState,
};

fn pod(name: &str, status: &str, phase: PodPhase, node: Option<&str>, age: u64) -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        phase,
        status: status.to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 0,
        node: node.map(str::to_owned),
        created: Some(ago(age)),
    }
}

fn node(name: &str, ready: NodeReady, pressures: Vec<NodePressure>, since_secs: u64) -> NodeRow {
    let at = ago(0) - std::time::Duration::from_secs(since_secs);
    NodeRow {
        name: name.to_owned(),
        ready,
        roles: vec![],
        unschedulable: false,
        kubelet_version: None,
        internal_ip: None,
        zone: None,
        allocatable_pods: None,
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: vec![],
        pressures,
        conditions: vec![
            NodeCondition {
                kind: "Ready".to_owned(),
                status: ConditionStatus::False,
                reason: String::new(),
                message: String::new(),
                last_transition: Some(at),
            },
            NodeCondition {
                kind: "MemoryPressure".to_owned(),
                status: ConditionStatus::True,
                reason: String::new(),
                message: String::new(),
                last_transition: Some(at),
            },
        ],
        created: None,
    }
}

fn deployment(rollout: RolloutState, available_since_secs: u64) -> DeploymentRow {
    DeploymentRow {
        namespace: "payments".to_owned(),
        name: "api".to_owned(),
        desired: 3,
        ready: 0,
        updated: 0,
        available: 0,
        rollout,
        paused: false,
        strategy: DeploymentStrategy::Recreate,
        images: vec![],
        conditions: vec![DeploymentCondition {
            kind: "Available".to_owned(),
            status: ConditionStatus::False,
            reason: String::new(),
            message: String::new(),
            last_transition: Some(ago(0) - std::time::Duration::from_secs(available_since_secs)),
        }],
        created: None,
    }
}

fn state_of(d: &super::Detection, k: D) -> Vec<FindingState> {
    d.of(k).iter().map(|f| f.state.clone()).collect()
}

/// pending (K: status words `CrashLoopBackOff`, `ImagePullBackOff`, `ErrImagePull` are kubectl's
/// STATUS words; the pod-lifecycle page read 2026-12-09 confirms CrashLoopBackOff is a kubectl
/// status, not a phase, and says nothing of the image words). Both map one to one.
#[test]
fn crash_loops_and_image_pulls_map_to_their_detectors() {
    let mut i = blank();
    i.pods = read(vec![
        pod("a", "CrashLoopBackOff", PodPhase::Running, Some("n"), 60),
        pod("b", "ImagePullBackOff", PodPhase::Pending, Some("n"), 60),
        pod("c", "ErrImagePull", PodPhase::Pending, Some("n"), 60),
        pod("d", "Running", PodPhase::Running, Some("n"), 60),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(d.of(D::CrashLoop).len(), 1);
    assert_eq!(d.of(D::ImagePull).len(), 2);
}

/// derived (P): a node NotReady for 59 s is `Waiting`, for 60 s is `Open` (hold 60 s, >=); a
/// pressure condition holds 5 min: 299 s waits, 300 s opens.
#[test]
fn node_findings_open_after_their_hold_times() {
    for (secs, expected_open) in [(59, false), (60, true)] {
        let mut i = blank();
        i.nodes = read(vec![node("n1", NodeReady::NotReady, vec![], secs)]);
        let d = detect_all(&i, &Thresholds::default());
        let open = state_of(&d, D::NodeDown)
            .iter()
            .all(|s| *s == FindingState::Open);
        assert_eq!(open, expected_open, "{secs}s");
        assert_eq!(d.of(D::NodeDown).len(), 1);
    }
    for (secs, expected_open) in [(299, false), (300, true)] {
        let mut i = blank();
        i.nodes = read(vec![node(
            "n1",
            NodeReady::Ready,
            vec![NodePressure::Memory],
            secs,
        )]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(d.of(D::NodePressure).len(), 1);
        let open = state_of(&d, D::NodePressure)
            .iter()
            .all(|s| *s == FindingState::Open);
        assert_eq!(open, expected_open, "{secs}s");
    }
}

/// derived (P): an unscheduled pod is a finding after 5 min (core's grace), `Waiting` for an
/// incident until 15 min: at 14 min `Waiting { opens at created + 15 min }`, at 15 min `Open`.
#[test]
fn a_pending_pod_opens_an_incident_after_fifteen_minutes() {
    let mut i = blank();
    i.pods = read(vec![pod("p", "Pending", PodPhase::Pending, None, 14)]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(
        state_of(&d, D::PendingPod),
        vec![FindingState::Waiting {
            opens_incident_at: ago(14) + std::time::Duration::from_mins(15)
        }]
    );
    i.pods = read(vec![pod("p", "Pending", PodPhase::Pending, None, 15)]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(state_of(&d, D::PendingPod), vec![FindingState::Open]);
    i.pods = read(vec![pod("p", "Pending", PodPhase::Pending, None, 4)]);
    assert_eq!(
        detect_all(&i, &Thresholds::default())
            .of(D::PendingPod)
            .len(),
        0
    );
}

/// derived (P): an unavailable Deployment holds 2 min: 119 s waits, 120 s opens; a stalled rollout
/// (progress deadline exceeded, K from core's rules) opens at once.
#[test]
fn rollouts_open_after_two_minutes_unavailable_or_at_once_when_stalled() {
    for (secs, open) in [(119, false), (120, true)] {
        let mut i = blank();
        i.deployments = read(vec![deployment(RolloutState::Complete, secs)]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(d.of(D::RolloutStuck).len(), 1);
        assert_eq!(
            state_of(&d, D::RolloutStuck) == vec![FindingState::Open],
            open,
            "{secs}"
        );
    }
    let mut i = blank();
    i.deployments = read(vec![deployment(RolloutState::Stalled, 1)]);
    let d = detect_all(&i, &Thresholds::default());
    assert!(
        d.of(D::RolloutStuck)
            .iter()
            .any(|f| f.state == FindingState::Open)
    );
}

/// derived (A1): with pods unread the pod detectors are `Unsupported`, with the reason; the
/// node ones still run.
#[test]
fn unread_pods_make_only_the_pod_detectors_unsupported() {
    let mut i = blank();
    i.nodes = read(vec![]);
    let d = detect_all(&i, &Thresholds::default());
    assert!(matches!(
        d.outcome(D::CrashLoop),
        Some(Outcome::Unsupported { .. })
    ));
    assert!(matches!(
        d.outcome(D::PendingPod),
        Some(Outcome::Unsupported { .. })
    ));
    assert!(matches!(d.outcome(D::NodeDown), Some(Outcome::Ran { .. })));
}
