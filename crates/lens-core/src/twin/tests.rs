//! Tests for the twin's closed tables (Wave 8 step 0). Expected values are `derived` by hand
//! from `docs/plans/wave-8.md` ("Detectors", the Severity paragraph) and never read back from the
//! engine's own tables.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]

use super::{DetectorKind, FindingKey, TwinBadge, TwinSeverity};
use crate::{ContextId, ObjectRef, ResourceKind};
use std::collections::BTreeSet;

/// derived: wave-8.md, Severity paragraph: "high for CrashLoop, RolloutStuck and NodeDown; medium
/// for ImagePull, PendingPod, NodePressure, ProbeFailing, Helm stuck and CertificateExpiry; low
/// for Restart, OomKill and EventSpike"; the Detectors table gives RiskyConfig "info severity".
#[test]
fn detector_severities_follow_the_plans_table() {
    use DetectorKind as D;
    use TwinSeverity as S;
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
            | DetectorKind::EventSpike => {
                assert!(detector.opens_incident(), "{detector:?}");
            }
        }
    }
}

/// derived: the plan's list has 15 rows (twelve incident detectors, RiskyConfig, VersionSupport,
/// PvcNearFull); `ALL` names each once and the stored codes and labels are unique.
#[test]
fn the_detector_list_is_complete_and_its_codes_are_unique() {
    assert_eq!(DetectorKind::ALL.len(), 15);
    let distinct: BTreeSet<DetectorKind> = DetectorKind::ALL.into_iter().collect();
    assert_eq!(distinct.len(), 15);
    let codes: BTreeSet<&str> = DetectorKind::ALL
        .into_iter()
        .map(DetectorKind::code)
        .collect();
    assert_eq!(codes.len(), 15, "a code is part of a stored key");
    let labels: BTreeSet<&str> = DetectorKind::ALL
        .into_iter()
        .map(DetectorKind::label)
        .collect();
    assert_eq!(labels.len(), 15);
}

/// derived: "an incident takes its findings' maximum" needs `High > Medium > Low > Info`.
#[test]
fn severity_orders_by_urgency() {
    assert!(TwinSeverity::High > TwinSeverity::Medium);
    assert!(TwinSeverity::Medium > TwinSeverity::Low);
    assert!(TwinSeverity::Low > TwinSeverity::Info);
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
/// same finding on every run". Over a grid of 15 detectors, 3 contexts, 3 namespaces (one none),
/// 2 kinds and 3 names: recomputing gives the same key, and 15*3*3*2*3 = 810 distinct inputs give
/// 810 distinct keys (a collision would merge two findings).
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
    assert_eq!(seen.len(), 810);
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

/// derived: wave-8.md state machine: only a paused or not-started twin is idle ("nothing is
/// watched"); every other badge means it is watching.
#[test]
fn only_paused_and_not_started_are_idle() {
    use TwinBadge as B;
    for (badge, idle) in [
        (B::Paused, true),
        (B::NotStarted, true),
        (B::ContextStale, false),
        (B::ModelUnreachable, false),
        (B::BudgetUsed, false),
        (B::NoModel, false),
        (B::Running, false),
    ] {
        assert_eq!(badge.is_idle(), idle, "{badge:?}");
    }
}
