//! The nine new detectors (Wave 32). Expected values: **P** cases are `derived` by hand from the
//! threshold named in the test (defaults in `Thresholds`, product choices of
//! `docs/plans/wave-32.md`); **K** cases say which Kubernetes fact they rest on and whether it was
//! read (`derived`, URL and date) or is `pending`. None is copied from the engine's output.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::testkit::{ago, blank, ctx, now, obj, read};
use super::{Outcome, detect_all};
use crate::sre::Thresholds;
use kubecortex_core::sre::{
    BudgetState, DeletingObject, DetectorKind as D, FindingState, Input, OperatorCondition,
    OperatorKind, Presence, ReadingValue, ReferenceCheck, ReferenceKind, ServiceLoadBalancer,
    VolumePhase, VolumeState,
};
use kubecortex_core::{EventRow, EventType, PodPhase, PodRow, ReadyCount, ResourceKind as K};

fn pod_ref(name: &str) -> kubecortex_core::ObjectRef {
    obj(K::Pod, Some("payments"), name)
}

fn check(name: &str, presence: Presence) -> ReferenceCheck {
    ReferenceCheck {
        from: pod_ref("api-1"),
        to_kind: ReferenceKind::ConfigMap,
        to_name: name.to_owned(),
        to_namespace: Some("payments".to_owned()),
        presence,
    }
}

/// derived (A1, design section 1 BrokenReference): a target the read found absent is a finding; a
/// refused read is "not checked", never missing; a found target is nothing.
#[test]
fn broken_reference_reports_missing_and_never_guesses_from_a_refused_read() {
    let mut i = blank();
    i.references = read(vec![
        check("checkout-config", Presence::Missing),
        check("present-config", Presence::Found),
        check(
            "hidden-config",
            Presence::Unknown {
                reason: "forbidden".to_owned(),
            },
        ),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    let found = d.of(D::BrokenReference);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].object, pod_ref("api-1"));
    assert!(found[0].readings.iter().any(|r| r.value
        == ReadingValue::Text("ConfigMap payments/checkout-config".to_owned())));
    match d.outcome(D::BrokenReference) {
        Some(Outcome::Ran { unchecked }) => {
            assert_eq!(unchecked.len(), 1);
            assert!(unchecked[0].contains("hidden-config"), "{unchecked:?}");
        }
        other => panic!("expected Ran, got {other:?}"),
    }
}

/// derived: one pod missing two ConfigMaps is two findings (the key carries the target).
#[test]
fn two_missing_targets_of_one_pod_are_two_findings() {
    let mut i = blank();
    i.references = read(vec![
        check("a", Presence::Missing),
        check("b", Presence::Missing),
    ]);
    assert_eq!(
        detect_all(&i, &Thresholds::default())
            .of(D::BrokenReference)
            .len(),
        2
    );
}

/// derived: an input not read is `Unsupported`, not "no broken references".
#[test]
fn an_unread_reference_input_is_unsupported() {
    let d = detect_all(&blank(), &Thresholds::default());
    assert_eq!(d.of(D::BrokenReference).len(), 0);
    assert!(matches!(
        d.outcome(D::BrokenReference),
        Some(Outcome::Unsupported { .. })
    ));
}

fn deleting(minutes: u64) -> DeletingObject {
    DeletingObject {
        object: obj(K::Namespace, None, "old-team"),
        deletion_requested: ago(minutes),
        finalizers: vec!["kubernetes".to_owned()],
    }
}

/// derived (P, threshold 10 min): 9 minutes is below it, 10 minutes meets it (>=), 61 minutes is
/// stuck for 3660 s. K: an object with a deletion timestamp stays while finalizers remain,
/// <https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/> read 2026-12-09.
#[test]
fn stuck_deleting_needs_the_threshold_and_names_the_finalizers() {
    for (minutes, expected) in [(9, 0), (10, 1), (61, 1)] {
        let mut i = blank();
        i.deleting = read(vec![deleting(minutes)]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(d.of(D::StuckDeleting).len(), expected, "{minutes} min");
    }
    let mut i = blank();
    i.deleting = read(vec![deleting(61)]);
    let d = detect_all(&i, &Thresholds::default());
    let f = d.of(D::StuckDeleting)[0];
    assert!(
        f.readings
            .iter()
            .any(|r| r.what == "Finalizers"
                && r.value == ReadingValue::Text("kubernetes".to_owned()))
    );
    assert!(
        f.readings
            .iter()
            .any(|r| r.what == "Deleting for" && r.value == ReadingValue::Int(61 * 60))
    );
}

fn lb(minutes: u64, has_address: bool) -> ServiceLoadBalancer {
    ServiceLoadBalancer {
        service: obj(K::Service, Some("payments"), "edge"),
        created: ago(minutes),
        has_address,
    }
}

/// derived (P, threshold 5 min): 4 min is early, 5 min is a finding, an address clears it.
#[test]
fn a_load_balancer_without_an_address_is_a_finding_after_five_minutes() {
    for (minutes, addr, expected) in [(4, false, 0), (5, false, 1), (90, false, 1), (90, true, 0)] {
        let mut i = blank();
        i.load_balancers = read(vec![lb(minutes, addr)]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(
            d.of(D::LoadBalancerNoAddress).len(),
            expected,
            "{minutes} {addr}"
        );
    }
}

/// pending (K): a PV phase `Failed` and a PVC phase `Lost` are the lost cases; the persistent
/// volumes page was cut off before its phase section when read on 2026-12-09, so this rests on
/// the design's wording ("PV Failed/Lost claims") only. Other phases are not findings.
#[test]
fn only_a_failed_volume_or_a_lost_claim_is_a_finding() {
    let mut i = blank();
    let v = |kind, name: &str, phase| VolumeState {
        object: obj(kind, None, name),
        phase,
    };
    i.volumes = read(vec![
        v(K::PersistentVolume, "pv-failed", VolumePhase::Failed),
        v(K::PersistentVolume, "pv-bound", VolumePhase::Bound),
        v(K::PersistentVolume, "pv-released", VolumePhase::Released),
        v(K::PersistentVolumeClaim, "claim-lost", VolumePhase::Lost),
        v(
            K::PersistentVolumeClaim,
            "claim-pending",
            VolumePhase::Pending,
        ),
        v(
            K::PersistentVolumeClaim,
            "claim-odd",
            VolumePhase::Other("Weird".to_owned()),
        ),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    let names: Vec<&str> = d
        .of(D::VolumeLost)
        .iter()
        .map(|f| f.object.name.as_str())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"pv-failed") && names.contains(&"claim-lost"));
}

fn budget(allowed: i32, since: Option<u64>) -> BudgetState {
    BudgetState {
        anchor: obj(K::Namespace, None, "payments"),
        budget: "api-pdb".to_owned(),
        disruptions_allowed: allowed,
        blocked_since: since.map(ago),
    }
}

/// derived (P, threshold 15 min): allowed 0 for 14 min is not yet, 15 min is; allowed 1 never;
/// allowed 0 with no recorded time is "not checked" (a missing time is not "long enough").
#[test]
fn a_blocking_budget_needs_zero_allowed_for_the_threshold() {
    let cases = [
        (0, Some(14), 0),
        (0, Some(15), 1),
        (1, Some(300), 0),
        (0, None, 0),
    ];
    for (allowed, since, expected) in cases {
        let mut i = blank();
        i.budgets = read(vec![budget(allowed, since)]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(
            d.of(D::DisruptionBudgetBlocking).len(),
            expected,
            "{allowed} {since:?}"
        );
        if let (0, None) = (allowed, since) {
            match d.outcome(D::DisruptionBudgetBlocking) {
                Some(Outcome::Ran { unchecked }) => assert_eq!(unchecked.len(), 1),
                other => panic!("{other:?}"),
            }
        }
    }
}

/// derived: two budgets in one namespace are two findings (the subject separates them).
#[test]
fn two_budgets_in_one_namespace_are_two_findings() {
    let mut a = budget(0, Some(60));
    a.budget = "a".to_owned();
    let mut b = budget(0, Some(60));
    b.budget = "b".to_owned();
    let mut i = blank();
    i.budgets = read(vec![a, b]);
    assert_eq!(
        detect_all(&i, &Thresholds::default())
            .of(D::DisruptionBudgetBlocking)
            .len(),
        2
    );
}

fn operator(minutes: u64) -> OperatorCondition {
    OperatorCondition {
        operator: OperatorKind::CertManager,
        anchor: obj(K::Namespace, None, "checkout"),
        subject: "Certificate/checkout-tls".to_owned(),
        condition: "Ready".to_owned(),
        reason: "Issuing".to_owned(),
        false_since: ago(minutes),
    }
}

/// derived (P, hold 5 min): false for 4 min is not a finding, 5 min is.
#[test]
fn a_false_operator_condition_must_hold_for_five_minutes() {
    for (minutes, expected) in [(4, 0), (5, 1)] {
        let mut i = blank();
        i.operator_conditions = read(vec![operator(minutes)]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(d.of(D::OperatorConditionFalse).len(), expected, "{minutes}");
    }
}

/// derived: the `Available` condition of an APIService is documented in the Kubernetes API
/// reference (`apiregistration.k8s.io/v1`, `APIServiceCondition`); the hold is the operator hold
/// (5 min, P): unavailable for 4 min is not a finding, 5 min is, and it is about the backing Service.
#[test]
fn an_unavailable_aggregated_api_is_a_finding_about_its_service_after_five_minutes() {
    let state = |minutes| kubecortex_core::sre::ApiServiceState {
        name: "v1beta1.metrics.example.com".to_owned(),
        backing: obj(K::Service, Some("monitoring"), "metrics-adapter"),
        reason: "MissingEndpoints".to_owned(),
        message: "endpoints for service/metrics-adapter have not been registered".to_owned(),
        false_since: ago(minutes),
    };
    for (minutes, expected) in [(4, 0), (5, 1)] {
        let mut i = blank();
        i.api_services = read(vec![state(minutes)]);
        let d = detect_all(&i, &Thresholds::default());
        let found = d.of(D::AggregatedApiUnavailable);
        assert_eq!(found.len(), expected, "{minutes}");
        if let Some(f) = found.first() {
            assert_eq!(f.object.name, "metrics-adapter");
        }
    }
}

fn refusal(message: &str, last_min: u64) -> EventRow {
    EventRow {
        namespace: "payments".to_owned(),
        involved: ("ReplicaSet".to_owned(), "api-7d9".to_owned()),
        event_type: EventType::Warning,
        reason: "FailedCreate".to_owned(),
        message: message.to_owned(),
        count: 4,
        first_seen: Some(ago(last_min + 3)),
        last_seen: Some(ago(last_min)),
    }
}

/// pending (K): the message wording of quota, webhook and Pod Security refusals ("exceeded
/// quota", "admission webhook ... denied the request", "violates PodSecurity") is from the
/// builder's memory of API server output and has no recorded documentation URL. P: a refusal
/// counts while it is under 30 min old (29 min yes, 31 min no).
#[test]
fn admission_refusals_are_recognised_and_must_be_recent() {
    let quota = "pods \"api-7d9-x\" is forbidden: exceeded quota: team-a, requested: pods=1, used: pods=10, limited: pods=10";
    let webhook = "admission webhook \"policy.example.com\" denied the request: no latest tags";
    let psa = "pods \"api\" is forbidden: violates PodSecurity \"restricted:latest\": privileged";
    let mut i = blank();
    i.events = read(vec![
        refusal(quota, 29),
        refusal(webhook, 29),
        refusal(psa, 29),
        refusal(quota, 31),
        refusal("some other failure", 1),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(d.of(D::AdmissionRefused).len(), 3);
}

fn pod(name: &str, phase: PodPhase, node: Option<&str>, age_min: u64) -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        phase,
        status: "ContainerCreating".to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 0,
        node: node.map(str::to_owned),
        created: Some(ago(age_min)),
    }
}

/// derived (P, grace 5 min = `PENDING_GRACE`): Pending on a node for 4 min is not stuck, 5 min
/// is; Pending with no node is `PendingPod`'s case, not this one; Running is never. K: Pending
/// covers time scheduled but not yet started, <https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/>
/// read 2026-12-09. The volume-attach event reading rests on pending K (reason names).
#[test]
fn stuck_after_scheduling_is_pending_on_a_node_past_the_grace() {
    let attach = EventRow {
        namespace: "payments".to_owned(),
        involved: ("Pod".to_owned(), "api-1".to_owned()),
        event_type: EventType::Warning,
        reason: "FailedAttachVolume".to_owned(),
        message: "AttachVolume.Attach failed for volume pvc-1".to_owned(),
        count: 2,
        first_seen: Some(ago(4)),
        last_seen: Some(ago(1)),
    };
    for (phase, node, age, expected) in [
        (PodPhase::Pending, Some("n1"), 4, 0),
        (PodPhase::Pending, Some("n1"), 5, 1),
        (PodPhase::Pending, None, 60, 0),
        (PodPhase::Running, Some("n1"), 60, 0),
    ] {
        let mut i = blank();
        i.pods = read(vec![pod("api-1", phase.clone(), node, age)]);
        i.events = read(vec![attach.clone()]);
        let d = detect_all(&i, &Thresholds::default());
        assert_eq!(
            d.of(D::StuckAfterScheduling).len(),
            expected,
            "{phase:?} {age}"
        );
    }
    let mut i = blank();
    i.pods = read(vec![pod("api-1", PodPhase::Pending, Some("n1"), 9)]);
    i.events = read(vec![attach]);
    let d = detect_all(&i, &Thresholds::default());
    let f = d.of(D::StuckAfterScheduling)[0];
    assert!(
        f.readings
            .iter()
            .any(|r| r.what == "Node" && r.value == ReadingValue::Text("n1".to_owned()))
    );
    assert!(f.readings.iter().any(|r| r.what == "Event"
        && matches!(&r.value, ReadingValue::Text(t) if t.contains("AttachVolume"))));
    assert_eq!(f.state, FindingState::Open);
    let _ = (now(), ctx(), Input::<u8>::unsupported("x"));
}
