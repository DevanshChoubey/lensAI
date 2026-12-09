//! Tests for the finding types' closed tables (moved from the twin in Wave 31; Wave 8 step 0). Expected values are `derived` by hand
//! from `docs/plans/wave-8.md` ("Detectors", the Severity paragraph) and never read back from the
//! engine's own tables.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]

use super::{DetectorKind, FindingKey, Severity};
use crate::{ContextId, ObjectRef, ResourceKind};
use std::collections::BTreeSet;

/// derived: wave-8.md, Severity paragraph: "high for CrashLoop, RolloutStuck and NodeDown; medium
/// for ImagePull, PendingPod, NodePressure, ProbeFailing, Helm stuck and CertificateExpiry; low
/// for Restart, OomKill and EventSpike"; the Detectors table gives RiskyConfig "info severity".
#[test]
fn detector_severities_follow_the_plans_table() {
    use DetectorKind as D;
    use Severity as S;
    let table = [
        (D::CrashLoop, S::High),
        (D::RolloutStuck, S::High),
        (D::NodeDown, S::High),
        (D::ImagePull, S::Medium),
        (D::PendingPod, S::Medium),
        (D::NodePressure, S::Medium),
        (D::ProbeFailing, S::Medium),
        (D::HelmReleaseStuck, S::Medium),
        (D::CertificateExpiry, S::Medium),
        (D::Restart, S::Low),
        (D::OomKill, S::Low),
        (D::EventSpike, S::Low),
        (D::RiskyConfig, S::Info),
    ];
    for (detector, severity) in table {
        assert_eq!(detector.severity(), severity, "{detector:?}");
    }
}

/// derived: wave-8.md, Detectors table: only RiskyConfig is stated to "never open an incident";
/// every other row of the table that is not a routine check opens one ("every finding opens an
/// incident at once"). VersionSupport and PvcNearFull have no stated severity or incident rule:
/// pending (recorded in wave-8.md, "Step 0 as built"), so they are not asserted here.
#[test]
fn only_the_routine_risky_config_is_stated_to_open_no_incident() {
    assert!(!DetectorKind::RiskyConfig.opens_incident());
    for detector in DetectorKind::ALL {
        match detector {
            DetectorKind::RiskyConfig
            | DetectorKind::VersionSupport
            | DetectorKind::PvcNearFull => {}
            DetectorKind::CrashLoop
            | DetectorKind::ImagePull
            | DetectorKind::PendingPod
            | DetectorKind::NodeDown
            | DetectorKind::NodePressure
            | DetectorKind::RolloutStuck
            | DetectorKind::OomKill
            | DetectorKind::Restart
            | DetectorKind::ProbeFailing
            | DetectorKind::HelmReleaseStuck
            | DetectorKind::CertificateExpiry
            | DetectorKind::EventSpike
            | DetectorKind::BrokenReference
            | DetectorKind::StuckDeleting
            | DetectorKind::LoadBalancerNoAddress
            | DetectorKind::VolumeLost
            | DetectorKind::DisruptionBudgetBlocking
            | DetectorKind::OperatorConditionFalse
            | DetectorKind::AggregatedApiUnavailable
            | DetectorKind::AdmissionRefused
            | DetectorKind::StuckAfterScheduling
            | DetectorKind::KubeletSkew => {
                assert!(detector.opens_incident(), "{detector:?}");
            }
        }
    }
}

/// derived: the plan's list had 15 rows (twelve incident detectors, RiskyConfig, VersionSupport,
/// PvcNearFull); Wave 32 adds the nine of the SRE agent design (section 1: BrokenReference,
/// StuckDeleting, LoadBalancerNoAddress, VolumeLost, DisruptionBudgetBlocking,
/// OperatorConditionFalse, AdmissionRefused, StuckAfterScheduling, KubeletSkew): 15 + 9 = 24.
/// `ALL` names each once, the first 15 keep their place and the stored codes and labels are unique.
#[test]
fn the_detector_list_is_complete_and_its_codes_are_unique() {
    assert_eq!(DetectorKind::ALL.len(), 25);
    assert_eq!(DetectorKind::ALL[0], DetectorKind::CrashLoop);
    assert_eq!(DetectorKind::ALL[14], DetectorKind::PvcNearFull);
    assert_eq!(DetectorKind::ALL[15], DetectorKind::BrokenReference);
    assert_eq!(DetectorKind::ALL[23], DetectorKind::KubeletSkew);
    let distinct: BTreeSet<DetectorKind> = DetectorKind::ALL.into_iter().collect();
    assert_eq!(distinct.len(), 25);
    assert_eq!(
        DetectorKind::ALL[24],
        DetectorKind::AggregatedApiUnavailable
    );
    let codes: BTreeSet<&str> = DetectorKind::ALL
        .into_iter()
        .map(DetectorKind::code)
        .collect();
    assert_eq!(codes.len(), 25, "a code is part of a stored key");
    let labels: BTreeSet<&str> = DetectorKind::ALL
        .into_iter()
        .map(DetectorKind::label)
        .collect();
    assert_eq!(labels.len(), 25);
}

/// derived: "an incident takes its findings' maximum" needs `High > Medium > Low > Info`.
#[test]
fn severity_orders_by_urgency() {
    assert!(Severity::High > Severity::Medium);
    assert!(Severity::Medium > Severity::Low);
    assert!(Severity::Low > Severity::Info);
}

fn pod(context: &str, ns: Option<&str>, kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId(context.to_owned()),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

/// derived: finding.rs, "derived from (context, detector, object), so the same condition is the
/// same finding on every run". Over a grid of 25 detectors, 3 contexts, 3 namespaces (one none),
/// 2 kinds and 3 names: recomputing gives the same key, and 25*3*3*2*3 = 1350 distinct inputs give
/// 1350 distinct keys (a collision would merge two findings).
#[test]
fn finding_keys_are_deterministic_and_distinct() {
    let mut seen = BTreeSet::new();
    for detector in DetectorKind::ALL {
        for context in ["staging-eu", "prod-payments", "kind-dev"] {
            for ns in [Some("payments"), Some("checkout"), None] {
                for kind in [ResourceKind::Pod, ResourceKind::Node] {
                    for name in ["a", "a-b", "b"] {
                        let object = pod(context, ns, kind, name);
                        let ctx = ContextId(context.to_owned());
                        let first = FindingKey::new(&ctx, detector, &object);
                        let second = FindingKey::new(&ctx, detector, &object.clone());
                        assert_eq!(first, second);
                        assert!(seen.insert(first), "collision for {detector:?} {object:?}");
                    }
                }
            }
        }
    }
    assert_eq!(seen.len(), 1350);
}

/// derived: the same pod name in two namespaces is two objects (wave-8.md Grouping: "two
/// same-named pods in different namespaces never merge"), so two keys.
#[test]
fn same_named_pods_in_two_namespaces_have_two_keys() {
    let ctx = ContextId("staging-eu".to_owned());
    let a = pod("staging-eu", Some("payments"), ResourceKind::Pod, "x");
    let b = pod("staging-eu", Some("checkout"), ResourceKind::Pod, "x");
    assert_ne!(
        FindingKey::new(&ctx, DetectorKind::CrashLoop, &a),
        FindingKey::new(&ctx, DetectorKind::CrashLoop, &b)
    );
}

/// pending (product choice, not a Kubernetes fact; plan `wave-32.md`, "Decisions that are mine"):
/// the nine new kinds' severities are the builder's table, asserted here so a change is visible.
/// They are not provenance for anything else.
#[test]
fn the_new_detectors_severities_are_the_plans_product_table() {
    use DetectorKind as D;
    use Severity as S;
    let table = [
        (D::BrokenReference, S::Medium),
        (D::StuckDeleting, S::Low),
        (D::LoadBalancerNoAddress, S::Medium),
        (D::VolumeLost, S::High),
        (D::DisruptionBudgetBlocking, S::Low),
        (D::OperatorConditionFalse, S::Medium),
        (D::AdmissionRefused, S::Medium),
        (D::StuckAfterScheduling, S::Medium),
        (D::KubeletSkew, S::Low),
        // Wave 37: pending product choice, like its neighbours (the mock draws it as a failing row).
        (D::AggregatedApiUnavailable, S::Medium),
    ];
    for (detector, severity) in table {
        assert_eq!(detector.severity(), severity, "{detector:?}");
    }
}

/// derived: a subject distinguishes two findings of one detector about one anchor object (two
/// disruption budgets in one namespace); without a subject the key is the old one.
#[test]
fn a_subject_separates_findings_about_one_anchor_object() {
    let ctx = ContextId("staging-eu".to_owned());
    let anchor = pod(
        "staging-eu",
        Some("payments"),
        ResourceKind::Namespace,
        "payments",
    );
    let plain = FindingKey::new(&ctx, DetectorKind::DisruptionBudgetBlocking, &anchor);
    let a = FindingKey::for_subject(
        &ctx,
        DetectorKind::DisruptionBudgetBlocking,
        &anchor,
        "pdb-a",
    );
    let b = FindingKey::for_subject(
        &ctx,
        DetectorKind::DisruptionBudgetBlocking,
        &anchor,
        "pdb-b",
    );
    assert_ne!(a, b);
    assert_ne!(a, plain);
    assert_eq!(
        a,
        FindingKey::for_subject(
            &ctx,
            DetectorKind::DisruptionBudgetBlocking,
            &anchor,
            "pdb-a"
        )
    );
}

/// derived: the channels reference (read 2026-12-09, `code.claude.com/docs/en/channels-reference`,
/// "Notification format"): Claude Code does not acknowledge channel events, so a written line
/// must outrank a failure, a failure a refusal, and a refusal a queued hand-over (which only says
/// the session was asked).
#[test]
fn a_push_outcome_that_says_more_outranks_one_that_says_less() {
    use crate::sre::ChannelPush as P;
    let written = P::Written {
        client: "editor".to_owned(),
        at: std::time::UNIX_EPOCH,
    };
    let failed = P::Failed {
        reason: "closed".to_owned(),
    };
    assert!(written.rank() > failed.rank());
    assert!(failed.rank() > P::NoSession.rank());
    // A queued hand-over says least: whatever the session then saw replaces it.
    assert!(P::NoSession.rank() > P::Queued.rank());
    assert_eq!(
        P::Off {
            reason: String::new()
        }
        .rank(),
        P::NoSession.rank()
    );
}

/// derived: a sent mark saved before Wave 35 has no `push` field and must still read (the book is
/// persisted); and the push state is never written, because it describes this run's
/// connections (docs/plans/wave-35.md, Design).
#[test]
fn a_sent_mark_saved_before_the_push_field_reads_and_the_push_is_never_saved() {
    use crate::sre::{ChannelPush, SentMark};
    let old = r#"{"at":{"secs_since_epoch":10,"nanos_since_epoch":0},"picked_up":null}"#;
    let mark: SentMark = serde_json::from_str(old).unwrap();
    assert_eq!(mark.push, None);
    let with_push = SentMark {
        push: Some(ChannelPush::Queued),
        ..mark
    };
    let written = serde_json::to_string(&with_push).unwrap();
    assert!(!written.contains("push"), "{written}");
}
