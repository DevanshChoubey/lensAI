//! Wave 30: the Tree's graph, its Filters column, and the health KubeCortex AI finds.
//!
//! provenance: derived from the fixture (`FixtureBackend::demo_with_owned_app_tree`): the
//! `checkout` Application records no resource health (`resourceHealthSource: appTree`); its
//! Deployment `shop/checkout-api` wants 2 replicas, has 2 updated and 1 available, so the rule
//! (`kubecortex_core::found_health`, the checks of `kubectl rollout status`) finds it
//! Progressing; the Pod `-2xkqp` waits in `CrashLoopBackOff` after 7 restarts, so it is Degraded
//! with `CrashLoopBackOff, 7 restarts`. The graph on Everything draws the Application, its 3
//! declared resources, the `ReplicaSet` and 2 Pods: 7 cards, so 6 connectors (a tree of n nodes
//! has n - 1 edges).

use super::super::tests::wait_until;
use super::support::{H, click, go, opened, shown, wait_for};
use egui_kittest::kittest::Queryable;
use kubecortex_api::FixtureBackend;

const WIDE: egui::Vec2 = egui::vec2(1600.0, 1400.0);

fn checkout_page() -> H {
    let mut h = opened(
        FixtureBackend::demo_with_owned_app_tree(),
        WIDE,
        egui::Key::Num2,
    );
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| shown(h, "checkout"));
    still(&mut h, "checkout");
    h.get_all_by_label("checkout")
        .next_back()
        .expect("the row")
        .click();
    h.run_steps(4);
    wait_for(&mut h, "Application in");
    h
}

/// Waits for the last widget labelled `label` to stop moving (the pane slides in after a click).
fn still(h: &mut H, label: &str) {
    crate::test_support::wait_still(h, label, |h| {
        h.query_all_by_label(label).next_back().map(|n| n.rect())
    });
}

fn drawn(h: &H) -> Option<(usize, usize)> {
    h.ctx
        .data(|d| d.get_temp::<(usize, usize)>(egui::Id::new("argo-graph-drawn")))
}

#[test]
fn the_graph_draws_one_connector_for_each_card_but_the_root() {
    let mut h = checkout_page();
    wait_until(&mut h, "the owned pods", |h| {
        drawn(h).is_some_and(|(cards, _)| cards == 7)
    });
    assert_eq!(drawn(&h), Some((7, 6)));
}

#[test]
fn health_the_controller_does_not_record_is_found_from_the_objects_status() {
    let mut h = checkout_page();
    still(&mut h, "Table");
    click(&mut h, "Table");
    wait_for(&mut h, "CrashLoopBackOff, 7 restarts");
    assert!(shown(&h, "Progressing"), "the Deployment's found health");
    assert!(shown(&h, "found"), "marked as found by KubeCortex AI");
    let info = h.query_by_label_contains("found by KubeCortex AI from the object's own status");
    assert!(info.is_some(), "the (i) says where the health comes from");
}

#[test]
fn the_filters_column_counts_and_narrows_the_tree() {
    // Derived: Health "Degraded (1)" is the crash-looping Pod alone; picking it keeps the Pod and
    // what is above it (ReplicaSet, Deployment), and drops the Service and ConfigMap.
    let mut h = checkout_page();
    click(&mut h, "Expand");
    click(&mut h, "Table");
    wait_for(&mut h, "Degraded (1)");
    click(&mut h, "Degraded (1)");
    h.run_steps(4);

    assert!(
        shown(&h, "checkout-api-7d9f8c6b5-2xkqp"),
        "the matching Pod"
    );
    assert!(!shown(&h, "old-flags"), "the ConfigMap does not match");
    assert!(
        !shown(&h, "checkout-api-7d9f8c6b5-9wq4m"),
        "the Pending Pod does not match"
    );
}
