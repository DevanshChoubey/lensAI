//! The Problems view: rows, causes, counts. Provenance: **P** cases are `derived` by hand from
//! the thresholds named in the test (defaults of `Thresholds`) and from the design's grouping
//! precedence (`docs/plans/2026-12-09-sre-agent-design.md`, "Grouping precedence": node, then
//! missing reference, then failing dependency, then owner); **M** cases from `design/mock/NOTES.md`
//! ("Feature gaps", Problems). Inputs are fictional rows; no expected value is copied from output.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::{Member, SHOWN, Word, build_view, short, why_of, word_of};
use crate::sre::detect::testkit::{ago, blank, ctx, now, obj, read};
use crate::sre::{Links, Thresholds};
use kubecortex_core::sre::{DetectorKind as D, GroupKind, Presence, ReferenceCheck, ReferenceKind};
use kubecortex_core::{
    ConditionStatus, NodeCondition, NodeReady, NodeRow, PENDING_GRACE, PodPhase, PodRow,
    ProblemInputs, ReadyCount, ResourceKind as K, find_problems,
};
use std::time::Duration;

fn pod(name: &str, status: &str, phase: PodPhase, node: Option<&str>, age_min: u64) -> PodRow {
    PodRow {
        namespace: "checkout".to_owned(),
        name: name.to_owned(),
        phase,
        status: status.to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 0,
        node: node.map(str::to_owned),
        created: Some(ago(age_min)),
    }
}

fn node_down(name: &str, secs: u64) -> NodeRow {
    let at = now() - Duration::from_secs(secs);
    NodeRow {
        name: name.to_owned(),
        ready: NodeReady::NotReady,
        roles: vec![],
        unschedulable: false,
        kubelet_version: None,
        internal_ip: None,
        zone: None,
        allocatable_pods: None,
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: vec![],
        pressures: vec![],
        conditions: vec![NodeCondition {
            kind: "Ready".to_owned(),
            status: ConditionStatus::False,
            reason: String::new(),
            message: "kubelet stopped posting status".to_owned(),
            last_transition: Some(at),
        }],
        created: None,
    }
}

/// The legacy rows, worked out the way `Api::problems` does (the same function).
fn legacy(i: &crate::sre::Inputs) -> Vec<kubecortex_core::Problem> {
    fn evidence<T: Clone>(
        input: &kubecortex_core::sre::Input<T>,
    ) -> Option<(Vec<T>, kubecortex_core::Freshness)> {
        match input {
            kubecortex_core::sre::Input::Read { rows, freshness } => {
                Some((rows.clone(), *freshness))
            }
            kubecortex_core::sre::Input::Unsupported { .. } => None,
        }
    }
    let pods = evidence(&i.pods);
    let nodes = evidence(&i.nodes);
    let context = ctx();
    find_problems(&ProblemInputs {
        context: &context,
        pods: pods.as_ref().map(|(rows, f)| kubecortex_core::Evidence {
            rows,
            freshness: *f,
        }),
        deployments: None,
        nodes: nodes.as_ref().map(|(rows, f)| kubecortex_core::Evidence {
            rows,
            freshness: *f,
        }),
        events: None,
        now: i.now,
        pending_grace: PENDING_GRACE,
    })
}

#[test]
fn a_down_node_and_the_crash_looping_pod_on_it_are_one_cause_named_by_the_node() {
    // derived P (design precedence: node first): the node has been NotReady for 120 s, more than
    // the 60 s hold; the pod on it is in CrashLoopBackOff (no hold). Both are open findings and
    // both are legacy rows, so one cause with two members, and the node row comes first (its
    // word is Failing as is the pod's, and it began 2 min ago against the pod's unknown time).
    let mut i = blank();
    i.nodes = read(vec![node_down("node-a", 120)]);
    i.pods = read(vec![pod(
        "api-1",
        "CrashLoopBackOff",
        PodPhase::Running,
        Some("node-a"),
        60,
    )]);
    let problems = legacy(&i);
    assert_eq!(problems.len(), 2);
    let mut links = Links::default();
    links
        .node_of
        .insert(obj(K::Pod, Some("checkout"), "api-1"), "node-a".to_owned());
    let view = build_view(&i, problems, &links, &Thresholds::default());
    assert_eq!(view.count(), 2);
    assert_eq!(view.causes.len(), 1);
    let cause = &view.causes[0];
    let shared = cause.shared.as_ref().expect("shared");
    assert_eq!(
        (shared.kind, shared.subject.as_str()),
        (GroupKind::Node, "node-a")
    );
    assert_eq!(cause.members.len(), 2);
    assert!(
        cause
            .members
            .iter()
            .all(|m| matches!(m, Member::Problem(_)))
    );
}

#[test]
fn a_pod_that_cannot_pull_and_points_at_a_missing_secret_is_one_cause_named_by_the_secret() {
    // derived P (design precedence: missing reference before owner): the pod is in
    // ImagePullBackOff (a legacy row), Pending on node-b for 30 min, which is past the 5 min
    // scheduled grace, so StuckAfterScheduling also finds it (Wave 32 plan table); the reference
    // check says Secret checkout/regcred is missing (a finding on the same pod). The pod has no
    // node link, so all three are one cause: the missing reference.
    let mut i = blank();
    i.pods = read(vec![pod(
        "bare-1",
        "ImagePullBackOff",
        PodPhase::Pending,
        Some("node-b"),
        30,
    )]);
    i.references = read(vec![ReferenceCheck {
        from: obj(K::Pod, Some("checkout"), "bare-1"),
        to_kind: ReferenceKind::Secret,
        to_name: "regcred".to_owned(),
        to_namespace: Some("checkout".to_owned()),
        presence: Presence::Missing,
    }]);
    let problems = legacy(&i);
    let view = build_view(&i, problems, &Links::default(), &Thresholds::default());
    assert_eq!(view.count(), 3);
    assert_eq!(view.causes.len(), 1);
    assert_eq!(view.causes[0].members.len(), 3);
    let shared = view.causes[0].shared.as_ref().expect("shared");
    assert_eq!(shared.kind, GroupKind::MissingReference);
    assert_eq!(shared.subject, "Secret checkout/regcred");
}

#[test]
fn a_legacy_row_still_waiting_out_its_hold_is_a_cause_of_its_own_and_is_counted_once() {
    // derived P: a pod Pending for 7 minutes is a legacy row (past the 5 min grace) but its
    // finding waits until the 15 min incident delay, so grouping leaves it out; it must still
    // be one row and one cause, and `count` must say 1.
    let mut i = blank();
    i.pods = read(vec![pod("slow-1", "Pending", PodPhase::Pending, None, 7)]);
    let problems = legacy(&i);
    assert_eq!(problems.len(), 1);
    let view = build_view(&i, problems, &Links::default(), &Thresholds::default());
    assert_eq!(view.count(), 1);
    assert_eq!(view.causes.len(), 1);
    assert!(view.causes[0].shared.is_none());
    assert_eq!(view.causes[0].members, vec![Member::Problem(0)]);
}

#[test]
fn checks_that_could_not_run_are_named_and_never_counted_as_ran() {
    // derived A1: with nothing read, none of the 16 shown detectors (the 15 of Wave 32 and Aggregated API unavailable) ran and each says why.
    let i = blank();
    let view = build_view(&i, Vec::new(), &Links::default(), &Thresholds::default());
    assert_eq!(view.ran, (0, 16));
    assert_eq!(view.unchecked.len(), SHOWN.len());
    assert!(view.unchecked.iter().all(|u| !u.ran && !u.why.is_empty()));
    assert_eq!(view.count(), 0);
}

#[test]
fn a_finding_reads_as_a_sentence_made_of_its_readings() {
    // derived M (NOTES, Problems): "Points at <target>, which does not exist."
    let mut i = blank();
    i.references = read(vec![ReferenceCheck {
        from: obj(K::Deployment, Some("checkout"), "cart-worker"),
        to_kind: ReferenceKind::ConfigMap,
        to_name: "cart-flags".to_owned(),
        to_namespace: Some("checkout".to_owned()),
        presence: Presence::Missing,
    }]);
    let view = build_view(&i, Vec::new(), &Links::default(), &Thresholds::default());
    assert_eq!(view.found.len(), 1);
    assert_eq!(
        why_of(&view.found[0]),
        "Points at ConfigMap checkout/cart-flags, which does not exist."
    );
    assert_eq!(word_of(D::BrokenReference), Word::AtRisk);
}

#[test]
fn durations_are_said_in_the_nearest_unit() {
    // derived M: the mock says "25m", "2h", "6 days"; 144 h is 6 d and 2112 h is 88 d.
    assert_eq!(short(Duration::from_secs(45)), "45s");
    assert_eq!(short(Duration::from_mins(25)), "25m");
    assert_eq!(short(Duration::from_hours(2)), "2h");
    assert_eq!(short(Duration::from_hours(144)), "6d");
    assert_eq!(short(Duration::from_hours(2112)), "88d");
}

#[test]
fn a_finding_whose_start_the_cluster_did_not_give_has_no_since() {
    // derived P: a reference check carries no time (`ReferenceCheck` has no field for one), so
    // the finding's `first_seen` is the moment it was checked; that is when it was found, not
    // when it began, and the view says "not reported" (None) rather than an age of 0.
    let mut i = blank();
    i.references = read(vec![ReferenceCheck {
        from: obj(K::Deployment, Some("checkout"), "cart-worker"),
        to_kind: ReferenceKind::ConfigMap,
        to_name: "cart-flags".to_owned(),
        to_namespace: Some("checkout".to_owned()),
        presence: Presence::Missing,
    }]);
    let view = build_view(&i, Vec::new(), &Links::default(), &Thresholds::default());
    assert_eq!(view.found.len(), 1);
    assert_eq!(view.since(Member::Found(0)), None);
}
