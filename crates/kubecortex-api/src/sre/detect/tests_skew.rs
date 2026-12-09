//! KubeletSkew. K rule read 2026-12-09 at <https://kubernetes.io/releases/version-skew-policy/>:
//! "kubelet must not be newer than kube-apiserver"; "may be up to three minor versions older
//! (kubelet < 1.25 may only be up to two minor versions older)". The page's own example: with
//! the API server at 1.37, supported kubelets are 1.37, 1.36, 1.35 and 1.34 (derived).

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::skew::parse_minor;
use super::testkit::{blank, read};
use super::{Outcome, detect_all};
use crate::sre::Thresholds;
use kubecortex_core::sre::{DetectorKind as D, Input};
use kubecortex_core::{NodeReady, NodeRow};

fn node(name: &str, version: Option<&str>) -> NodeRow {
    NodeRow {
        name: name.to_owned(),
        ready: NodeReady::Ready,
        roles: vec![],
        unschedulable: false,
        kubelet_version: version.map(str::to_owned),
        internal_ip: None,
        zone: None,
        allocatable_pods: None,
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: vec![],
        pressures: vec![],
        conditions: vec![],
        created: None,
    }
}

/// derived from the page's example: server 1.37 accepts 1.37 to 1.34 and refuses 1.33 (four
/// behind) and 1.38 (newer).
#[test]
fn the_pages_example_decides_which_kubelets_are_in_skew() {
    let mut i = blank();
    i.server_version = read(vec!["v1.37.1".to_owned()]);
    i.nodes = read(vec![
        node("n-137", Some("v1.37.0")),
        node("n-136", Some("v1.36.4")),
        node("n-135", Some("v1.35.0")),
        node("n-134", Some("v1.34.9")),
        node("n-133", Some("v1.33.1")),
        node("n-138", Some("v1.38.0")),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    let mut bad: Vec<&str> = d
        .of(D::KubeletSkew)
        .iter()
        .map(|f| f.object.name.as_str())
        .collect();
    bad.sort_unstable();
    assert_eq!(bad, ["n-133", "n-138"]);
}

/// derived from the "kubelet < 1.25: two minors" clause: server 1.26, kubelet 1.23 is 3 behind
/// and below 1.25, so out; kubelet 1.24 is 2 behind, in.
#[test]
fn a_kubelet_below_1_25_may_be_only_two_minors_behind() {
    let mut i = blank();
    i.server_version = read(vec!["v1.26.0".to_owned()]);
    i.nodes = read(vec![
        node("old", Some("v1.23.0")),
        node("ok", Some("v1.24.0")),
    ]);
    let d = detect_all(&i, &Thresholds::default());
    let bad: Vec<&str> = d
        .of(D::KubeletSkew)
        .iter()
        .map(|f| f.object.name.as_str())
        .collect();
    assert_eq!(bad, ["old"]);
}

/// derived: a kubelet that has not reported a version is "not checked", an unreadable version
/// too; neither is a finding nor fine.
#[test]
fn an_unreported_or_unreadable_version_is_not_checked() {
    let mut i = blank();
    i.server_version = read(vec!["v1.35.2".to_owned()]);
    i.nodes = read(vec![node("a", None), node("b", Some("banana"))]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(d.of(D::KubeletSkew).len(), 0);
    match d.outcome(D::KubeletSkew) {
        Some(Outcome::Ran { unchecked }) => assert_eq!(unchecked.len(), 2),
        other => panic!("{other:?}"),
    }
}

/// derived: no server version means the detector cannot run.
#[test]
fn without_a_server_version_the_detector_is_unsupported() {
    let mut i = blank();
    i.nodes = read(vec![node("a", Some("v1.35.0"))]);
    i.server_version = Input::unsupported("metrics down");
    assert!(matches!(
        detect_all(&i, &Thresholds::default()).outcome(D::KubeletSkew),
        Some(Outcome::Unsupported { .. })
    ));
}

/// derived: the text forms a server reports: a leading `v`, a suffix after the patch.
#[test]
fn versions_parse_with_a_v_and_a_provider_suffix() {
    assert_eq!(parse_minor("v1.35.2"), Some((1, 35)));
    assert_eq!(parse_minor("v1.35.2-eks-1234"), Some((1, 35)));
    assert_eq!(parse_minor("1.34"), Some((1, 34)));
    assert_eq!(parse_minor("v1.35+"), Some((1, 35)));
    assert_eq!(parse_minor("banana"), None);
}
