//! Grouping. Expected groupings are `derived` from the design's "Grouping precedence" (a finding
//! joins one issue only, by the first key that applies: node down or pressure, then missing
//! reference, then failing dependency, then owner; issue identity is (context, key kind, key
//! object)) and wave-8.md "Grouping" ("two same-named pods in different namespaces never merge",
//! "never grouped by name similarity", a Deployment finding joins the pods it controls).

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::detect::testkit::{blank, obj};
use super::group::{Links, group_findings};
use kubecortex_core::sre::{
    DetectorKind as D, Finding, GroupKind, Input, Presence, ReferenceCheck, ReferenceKind,
};
use kubecortex_core::{ObjectRef, ResourceKind as K};
use std::collections::BTreeMap;

fn find(detector: D, object: ObjectRef) -> Finding {
    let mut i = blank();
    i.now = super::detect::testkit::now();
    let key = kubecortex_core::sre::FindingKey::new(&i.context, detector, &object);
    Finding {
        key,
        detector,
        namespace: object.namespace.clone(),
        object,
        context: i.context.clone(),
        severity: detector.severity(),
        first_seen: i.now,
        last_seen: i.now,
        checked_at: i.now,
        freshness: kubecortex_core::Freshness::Live,
        readings: vec![],
        state: kubecortex_core::sre::FindingState::Open,
    }
}

fn broken(pod: &ObjectRef, target: &str) -> Finding {
    let mut f = find(D::BrokenReference, pod.clone());
    f.readings.push(kubecortex_core::sre::Reading {
        what: "Missing".to_owned(),
        value: kubecortex_core::sre::ReadingValue::Text(target.to_owned()),
        unit: kubecortex_core::sre::ReadingUnit::None,
    });
    f
}

fn pod(ns: &str, name: &str) -> ObjectRef {
    obj(K::Pod, Some(ns), name)
}

fn node(name: &str) -> ObjectRef {
    obj(K::Node, None, name)
}

fn kinds(groups: &[super::group::Group]) -> Vec<(GroupKind, usize)> {
    let mut v: Vec<_> = groups.iter().map(|g| (g.kind, g.findings.len())).collect();
    v.sort();
    v
}

/// Pods on a down node join the node's issue, not their owners'.
#[test]
fn pods_on_a_down_node_join_the_node_issue() {
    let a = pod("payments", "api-1");
    let b = pod("payments", "api-2");
    let findings = vec![
        find(D::NodeDown, node("n1")),
        find(D::CrashLoop, a.clone()),
        find(D::PendingPod, b.clone()),
        find(D::CrashLoop, pod("payments", "elsewhere")),
    ];
    let mut links = Links::default();
    links.node_of.insert(a, "n1".to_owned());
    links.node_of.insert(b, "n1".to_owned());
    let groups = group_findings(&findings, &links);
    assert_eq!(
        kinds(&groups),
        vec![(GroupKind::Node, 3), (GroupKind::Owner, 1)]
    );
    let node_group = groups.iter().find(|g| g.kind == GroupKind::Node).unwrap();
    assert_eq!(node_group.subject, "n1");
}

/// A node that is merely listed on a pod but has no node finding does not make a node issue.
#[test]
fn a_healthy_node_does_not_group_its_pods() {
    let a = pod("payments", "api-1");
    let mut links = Links::default();
    links.node_of.insert(a.clone(), "n1".to_owned());
    let groups = group_findings(&[find(D::CrashLoop, a)], &links);
    assert_eq!(kinds(&groups), vec![(GroupKind::Owner, 1)]);
}

/// Node beats missing reference: a pod on a down node that also has a missing ConfigMap goes to
/// the node; two pods missing the same ConfigMap form one issue; a different ConfigMap is another.
#[test]
fn precedence_node_then_missing_reference() {
    let on_node = pod("payments", "a");
    let b = pod("payments", "b");
    let c = pod("payments", "c");
    let d = pod("payments", "d");
    let findings = vec![
        find(D::NodeDown, node("n1")),
        broken(&on_node, "ConfigMap payments/cfg"),
        find(D::CrashLoop, on_node.clone()),
        broken(&b, "ConfigMap payments/cfg"),
        find(D::PendingPod, b.clone()),
        broken(&c, "ConfigMap payments/cfg"),
        broken(&d, "ConfigMap payments/other"),
    ];
    let mut links = Links::default();
    links.node_of.insert(on_node, "n1".to_owned());
    let groups = group_findings(&findings, &links);
    assert_eq!(
        kinds(&groups),
        vec![
            (GroupKind::Node, 3),
            (GroupKind::MissingReference, 1),
            (GroupKind::MissingReference, 3),
        ]
    );
    assert!(
        groups
            .iter()
            .any(|g| g.subject == "ConfigMap payments/cfg" && g.findings.len() == 3)
    );
}

/// Missing reference beats failing dependency beats owner.
#[test]
fn precedence_missing_reference_then_dependency_then_owner() {
    let a = pod("payments", "a");
    let b = pod("payments", "b");
    let c = pod("payments", "c");
    let owner = obj(K::Deployment, Some("payments"), "api");
    let findings = vec![
        broken(&a, "Secret payments/s"),
        find(D::CrashLoop, a.clone()),
        find(D::CrashLoop, b.clone()),
        find(D::CrashLoop, c.clone()),
    ];
    let mut links = Links::default();
    links
        .depends_on
        .insert(a.clone(), "Service payments/db".to_owned());
    links
        .depends_on
        .insert(b.clone(), "Service payments/db".to_owned());
    links.owner_of.insert(a, owner.clone());
    links.owner_of.insert(b, owner.clone());
    links.owner_of.insert(c, owner);
    let groups = group_findings(&findings, &links);
    // a: missing reference (2 findings); b: failing dependency; c: owner.
    assert_eq!(
        kinds(&groups),
        vec![
            (GroupKind::MissingReference, 2),
            (GroupKind::FailingDependency, 1),
            (GroupKind::Owner, 1),
        ]
    );
}

/// Pods of one Deployment form one owner issue, with the Deployment's own finding; a pod with an
/// unknown owner is its own; same-named pods in two namespaces never merge.
#[test]
fn owner_groups_join_by_owner_and_never_by_name() {
    let owner = obj(K::Deployment, Some("payments"), "api");
    let p1 = pod("payments", "api-1");
    let p2 = pod("payments", "api-2");
    let x1 = pod("payments", "x");
    let x2 = pod("checkout", "x");
    let findings = vec![
        find(D::RolloutStuck, owner.clone()),
        find(D::CrashLoop, p1.clone()),
        find(D::CrashLoop, p2.clone()),
        find(D::CrashLoop, x1),
        find(D::CrashLoop, x2),
    ];
    let mut links = Links::default();
    links.owner_of.insert(p1, owner.clone());
    links.owner_of.insert(p2, owner);
    let groups = group_findings(&findings, &links);
    assert_eq!(
        kinds(&groups),
        vec![
            (GroupKind::Owner, 1),
            (GroupKind::Owner, 1),
            (GroupKind::Owner, 3)
        ]
    );
}

/// Same input in any order gives the same groups (rule A7), with ids from (context, kind, subject).
#[test]
fn grouping_is_order_independent_and_ids_are_deterministic() {
    let a = pod("payments", "a");
    let b = pod("payments", "b");
    let findings = vec![
        broken(&a, "ConfigMap payments/c"),
        broken(&b, "ConfigMap payments/c"),
        find(D::CrashLoop, a),
    ];
    let mut reversed = findings.clone();
    reversed.reverse();
    let l = Links::default();
    let one = group_findings(&findings, &l);
    let two = group_findings(&reversed, &l);
    assert_eq!(one, two);
    assert_eq!(
        one[0].id().as_str(),
        "staging-eu|missing-reference|ConfigMap payments/c"
    );
    let _ = (
        BTreeMap::<u8, u8>::new(),
        Input::<u8>::unsupported("x"),
        Presence::Found,
        ReferenceCheck {
            from: node("n"),
            to_kind: ReferenceKind::Role,
            to_name: String::new(),
            to_namespace: None,
            presence: Presence::Found,
        },
    );
}
