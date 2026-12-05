//! What the app opens and drops for these screens, seen from the backend (rule D4): the probe
//! counts the watches alive and the reads made, so no test waits on timing to decide an outcome.
//! Dropping a watch aborts its task asynchronously, so a test waits (bounded) for the count to
//! fall, and for "nothing opened" it steps a few frames first.
//!
//! provenance: derived from the wave-4 plan (task Q: open on visit, drop on leave and on context
//! switch; discovery once per context open; metrics every 15 s on the app clock while Overview
//! or Nodes is shown) and rule D4.

use super::rig::{self, H, WIDE, see};
use crate::app::probe::{Live, probed};
use crate::app::tests::{TestClock, wait_until};
use egui_kittest::kittest::Queryable;
use kubecortex_core::ResourceKind;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn staging() -> (H, Arc<TestClock>, Arc<Live>) {
    let (mut h, clock, live) = probed(WIDE);
    crate::app::probe::open_staging(&mut h);
    (h, clock, live)
}

fn kinds(live: &Live) -> Vec<(String, ResourceKind)> {
    live.kinds()
}

fn staging_of(kind: ResourceKind) -> (String, ResourceKind) {
    ("staging-eu".to_owned(), kind)
}

#[test]
fn a_list_watch_opens_on_visit_and_drops_on_leave() {
    let (mut h, _clock, live) = staging();
    h.run_steps(3);
    assert_eq!(kinds(&live), vec![], "nothing is watched before a visit");
    rig::go(&mut h, "Services");
    wait_until(&mut h, "the services watch", |_| {
        kinds(&live) == vec![staging_of(ResourceKind::Service)]
    });
    rig::go(&mut h, "Nodes");
    wait_until(&mut h, "the watch to stop", |_| kinds(&live).is_empty());
}

#[test]
fn switching_context_drops_the_watch_and_opens_it_again_in_the_new_context() {
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Services");
    wait_until(&mut h, "the services watch", |_| {
        kinds(&live) == vec![staging_of(ResourceKind::Service)]
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    // Wave 21 X3: kind-dev opens on its Overview; its Services are a tab of their own. Staging's
    // Services watch stops either way (no screen of staging is on show).
    wait_until(&mut h, "staging's watch to stop", |_| {
        !kinds(&live).contains(&staging_of(ResourceKind::Service))
    });
    h.run_steps(3);
    rig::go(&mut h, "Services");
    wait_until(&mut h, "the watch to move", |_| {
        kinds(&live) == vec![("kind-dev".to_owned(), ResourceKind::Service)]
    });
}

#[test]
fn a_namespace_scope_restarts_a_namespaced_list_but_not_a_cluster_scoped_one() {
    // derived: Volumes are cluster-scoped (`KindList::is_namespaced`), so the scope does not
    // narrow them and the watch is left running.
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Volumes");
    wait_until(&mut h, "the volumes watch", |_| {
        live.kind_opens.load(Ordering::SeqCst) == 1
    });
    h.get_by_label("Namespace scope: All namespaces").click();
    wait_until(&mut h, "the namespace list in the popup", |h| {
        h.query_all_by_label("checkout").count() >= 1
    });
    h.run_steps(3);
    h.get_all_by_label("checkout")
        .last()
        .expect("the popup entry")
        .click();
    wait_until(&mut h, "the scope to change", |h| {
        h.query_by_label_contains("Namespace scope: checkout")
            .is_some()
    });
    h.run_steps(5);
    assert_eq!(live.kind_opens.load(Ordering::SeqCst), 1, "not restarted");
    rig::go(&mut h, "Services");
    wait_until(&mut h, "the services watch", |_| {
        live.kind_opens.load(Ordering::SeqCst) == 2
    });
    // The volumes watch is dropped by aborting its task, which finishes asynchronously (see the
    // module doc), so wait (bounded) for it to go rather than reading the count straight away.
    wait_until(&mut h, "only the services watch to be left", |_| {
        kinds(&live) == vec![staging_of(ResourceKind::Service)]
    });
    assert_eq!(live.kind_opens.load(Ordering::SeqCst), 2, "no extra opens");
}

#[test]
fn overview_opens_its_extra_watches_and_drops_them_on_leave() {
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Overview");
    let wanted: Vec<_> = [
        ResourceKind::StatefulSet,
        ResourceKind::DaemonSet,
        ResourceKind::Job,
        ResourceKind::Service,
        ResourceKind::Ingress,
        ResourceKind::ConfigMap,
    ]
    .into_iter()
    .map(staging_of)
    .collect();
    wait_until(&mut h, "the overview watches", |_| {
        let mut open = kinds(&live);
        open.sort();
        let mut want = wanted.clone();
        want.sort();
        open == want && live.secrets()
    });
    rig::go(&mut h, "Pods");
    wait_until(&mut h, "the watches to stop", |_| {
        kinds(&live).is_empty() && !live.secrets()
    });
}

#[test]
fn the_secrets_screen_watches_secrets_while_shown() {
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Secrets");
    wait_until(&mut h, "the secrets watch", |_| live.secrets());
    see(&mut h, "Values stay hidden");
    rig::go(&mut h, "Nodes");
    wait_until(&mut h, "the watch to stop", |_| !live.secrets());
}

#[test]
fn discovery_is_asked_once_when_a_context_opens_not_on_every_screen() {
    let (mut h, _clock, live) = staging();
    wait_until(&mut h, "discovery", |_| {
        live.discovers.load(Ordering::SeqCst) == 1
    });
    rig::go(&mut h, "Services");
    rig::go(&mut h, "Overview");
    rig::go(&mut h, "Jobs");
    h.run_steps(5);
    assert_eq!(live.discovers.load(Ordering::SeqCst), 1);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "discovery of the next context", |_| {
        live.discovers.load(Ordering::SeqCst) == 2
    });
}

#[test]
fn node_metrics_are_polled_every_15_seconds_of_the_app_clock_while_overview_is_shown() {
    let (mut h, clock, live) = staging();
    rig::go(&mut h, "Overview");
    wait_until(&mut h, "the first read", |_| live.metrics() == 1);
    // 14 s on the app clock: not due. No sleeping decides this: the clock is moved by hand.
    clock.advance(14);
    h.run_steps(5);
    assert_eq!(live.metrics(), 1, "not due at 14 s");
    clock.advance(1);
    wait_until(&mut h, "the second read at 15 s", |_| live.metrics() == 2);
    // Leaving stops the poll: time moving on reads nothing.
    rig::go(&mut h, "Pods");
    clock.advance(60);
    h.run_steps(5);
    assert_eq!(live.metrics(), 2, "no poll off Overview and Nodes");
    // Coming back asks at once.
    rig::go(&mut h, "Overview");
    wait_until(&mut h, "a read on return", |_| live.metrics() == 3);
}

#[test]
fn nodes_polls_metrics_too_and_other_screens_do_not() {
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Pods");
    h.run_steps(5);
    assert_eq!(live.metrics(), 0);
    rig::go(&mut h, "Nodes");
    wait_until(&mut h, "the nodes read", |_| live.metrics() == 1);
}

#[test]
fn a_detail_is_read_once_however_many_frames_draw_it() {
    let (mut h, _clock, live) = staging();
    rig::go(&mut h, "Services");
    see(&mut h, "Live, watching 4 services");
    h.get_by_label("checkout-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    see(&mut h, "Close details");
    h.run_steps(10);
    assert_eq!(live.details.load(Ordering::SeqCst), 1);
}

#[test]
fn a_custom_kind_is_watched_only_while_the_custom_resources_screen_is_shown() {
    // derived: the fixture's staging-eu serves cert-manager.io `Certificate` (`demo_kinds.rs`).
    let (mut h, _clock, live) = staging();
    h.state_mut()
        .watch_custom_for_test(kubecortex_core::CrdKind {
            group: "cert-manager.io".to_owned(),
            version: "v1".to_owned(),
            kind: "Certificate".to_owned(),
            plural: "certificates".to_owned(),
            namespaced: true,
            access: kubecortex_core::Access::Listable,
        });
    h.run_steps(5);
    assert!(!live.custom(), "asked for, but the screen is not shown");
    rig::go(&mut h, "Custom resources");
    wait_until(&mut h, "the custom watch", |_| live.custom());
    rig::go(&mut h, "Pods");
    wait_until(&mut h, "the watch to stop", |_| !live.custom());
}
