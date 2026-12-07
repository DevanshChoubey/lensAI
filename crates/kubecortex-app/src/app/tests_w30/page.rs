//! Wave 30 tests of the application page: the Tree's Workloads and Everything scopes, the
//! Changes tab's events, an issue's jump to Changes, and the deletion header.
//!
//! Expected values are derived by hand from the fixtures (rule: never the engine's output):
//! `FixtureBackend::demo_with_owned` gives `staging-eu`'s `checkout` Application (destination
//! `https://kubernetes.default.svc`, namespace `shop`; declared Deployment `shop/checkout-api`,
//! Service `shop/checkout-api` and `ConfigMap` `shop/old-flags`) a `ReplicaSet`
//! `checkout-api-7d9f8c6b5` owned by the Deployment, two Pods `-2xkqp` (Running) and `-9wq4m`
//! (Pending) owned by the `ReplicaSet`, a Forbidden Jobs read, and eight events in `shop`.

use super::super::tests::wait_until;
use super::support::{H, click, go, opened, shown, wait_for};
use egui_kittest::kittest::{NodeT as _, Queryable};
use kubecortex_api::FixtureBackend;

/// A window wide enough for the page's tables.
const WIDE: egui::Vec2 = egui::vec2(1600.0, 1400.0);

/// The `checkout` Application's pane on the `GitOps` list over `backend`.
fn checkout(backend: FixtureBackend) -> H {
    let mut h = opened(backend, WIDE, egui::Key::Num2);
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the applications", |h| shown(h, "checkout"));
    h.get_all_by_label("checkout")
        .next_back()
        .expect("the row")
        .click();
    h.run_steps(4);
    wait_for(&mut h, "Application in");
    h
}

/// Whether every widget whose label ends with `text` is disabled, and there is at least one.
fn all_disabled_ending(h: &H, text: &str) -> bool {
    let mut nodes = h
        .query_all_by_label_contains(text)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(text))
        })
        .peekable();
    nodes.peek().is_some() && nodes.all(|n| n.accesskit_node().is_disabled())
}

#[test]
fn everything_shows_the_replicaset_and_pods_and_names_the_refused_jobs() {
    // Derived: Everything is the default scope (mock `atmode:"all"`). The Deployment owns the
    // ReplicaSet, which owns both Pods (ownerReferences in the fixture); Jobs answer Forbidden,
    // so they are named as not read, never drawn as none. Wave 30 (the owner's review,
    // 2026-12-07: no banners, no raw HTTP text in the main view): the refusal is one compact
    // line, "(refused)", and the server's words are behind a click, not in the line.
    let mut h = checkout(FixtureBackend::demo_with_owned());
    click(&mut h, "Table");
    wait_for(&mut h, "checkout-api-7d9f8c6b5-9wq4m");
    assert!(shown(&h, "checkout-api-7d9f8c6b5-2xkqp"), "the Running pod");
    assert!(shown(&h, "phase Pending"), "a pod's phase, as reported");
    assert!(
        shown(&h, "Jobs could not be read in shop (refused)"),
        "the refusal"
    );
    assert!(
        !shown(&h, "jobs.batch is forbidden"),
        "the server's words are not in the line"
    );
    click(&mut h, "Jobs could not be read in shop (refused)");
    wait_for(&mut h, "jobs.batch is forbidden");
    assert!(shown(&h, "old-flags"), "Everything keeps the ConfigMap");
}

#[test]
fn workloads_drops_the_service_and_configmap_and_declared_drops_the_owned() {
    // Derived: Workloads keeps a declared resource only if it is a workload kind (mock
    // `W29_WL`): the Deployment stays, the ConfigMap goes. Declared shows no owned object.
    let mut h = checkout(FixtureBackend::demo_with_owned());
    click(&mut h, "Table");
    click(&mut h, "Workloads");
    wait_for(&mut h, "checkout-api-7d9f8c6b5-9wq4m");
    assert!(!shown(&h, "old-flags"), "the ConfigMap is not a workload");
    click(&mut h, "Declared");
    h.run_steps(4);
    assert!(
        shown(&h, "old-flags"),
        "Declared lists every declared resource"
    );
    assert!(
        !shown(&h, "checkout-api-7d9f8c6b5"),
        "Declared draws no owned object"
    );
}

#[test]
fn changes_list_the_five_newest_events_of_the_deployment_and_what_it_owns() {
    // Derived from the fixture's events (minutes before its epoch): about the Deployment
    // checkout-api and what it owns there are 7 (ScalingReplicaSet 30, SuccessfulCreate 29,
    // Scheduled 28, Pulled 27, Started 26, BackOff 5, FailedScheduling 3); the one about
    // Deployment web is not its. Newest first, 5 shown: FailedScheduling, BackOff, Started,
    // Pulled, Scheduled; then "2 more" (SuccessfulCreate and ScalingReplicaSet).
    let mut h = checkout(FixtureBackend::demo_with_owned());
    click(&mut h, "Changes");
    wait_for(
        &mut h,
        "FailedScheduling (Pod checkout-api-7d9f8c6b5-9wq4m)",
    );
    for shown_now in [
        "BackOff (Pod checkout-api-7d9f8c6b5-2xkqp)",
        "Started (Pod checkout-api-7d9f8c6b5-2xkqp)",
        "Pulled (Pod checkout-api-7d9f8c6b5-2xkqp)",
        "Scheduled (Pod checkout-api-7d9f8c6b5-2xkqp)",
        "2 more",
    ] {
        assert!(shown(&h, shown_now), "{shown_now}");
    }
    // Derived: Jobs answer Forbidden, so their events cannot be told apart: Changes says so, in
    // one compact line without the server's words.
    assert!(
        shown(&h, "Jobs could not be read in shop (refused)"),
        "the refusal"
    );
    assert!(!shown(&h, "jobs.batch is forbidden"), "no raw server text");
    for hidden in [
        "SuccessfulCreate (ReplicaSet",
        "ScalingReplicaSet (Deployment checkout-api)",
        "(Deployment web)",
    ] {
        assert!(!shown(&h, hidden), "{hidden} is not listed");
    }
    assert!(
        !shown(&h, "Recent events per resource: Unsupported"),
        "the old Unsupported line is gone"
    );
}

#[test]
fn an_issue_about_a_declared_resource_jumps_to_its_changes() {
    // Derived: with the Deployment Degraded, the engine's issue names "Deployment
    // checkout-api" (story.rs `app_issues`); the mock's issue offers "Review changes", which
    // opens the Changes tab (`w29jump` with `data-tab`).
    let mut h = checkout(FixtureBackend::demo_checkout_degraded());
    wait_for(&mut h, "Deployment is Degraded");
    h.get_all_by_label("Deployment is Degraded")
        .next_back()
        .expect("the issue")
        .click();
    h.run_steps(4);
    h.query_all_by_label_contains("Review changes")
        .next()
        .expect("the jump")
        .click();
    h.run_steps(4);
    wait_for(&mut h, "From the issue: Deployment checkout-api");
    assert!(!shown(&h, "Everything"), "the Tree's switches are gone");
}

#[test]
fn a_deleted_application_says_so_and_turns_off_sync_and_auto_sync() {
    // Derived: the fixture's `checkout` has a deletionTimestamp and the finalizer
    // resources-finalizer.argocd.argoproj.io; the mock's header (`a.term`) shows the deletion
    // with the finalizer and turns off Sync and the auto-sync switch with the reason.
    let mut h = checkout(FixtureBackend::demo_checkout_deleting());
    wait_for(
        &mut h,
        "held by finalizer resources-finalizer.argocd.argoproj.io",
    );
    assert!(shown(&h, "Deleting since"), "the deletion line");
    assert!(
        all_disabled_ending(&h, "Suspend auto-sync"),
        "auto-sync is off"
    );
    assert!(all_disabled_ending(&h, "Sync"), "Sync is off");
    assert!(
        shown(&h, "Not while the application is being deleted"),
        "the reason"
    );
}

#[test]
fn the_expanded_page_counts_each_resources_recent_events() {
    // Derived: the mock draws the "Recent events" column on the expanded page only. The
    // Deployment checkout-api has 7 events with what it owns (see above); the Service
    // checkout-api has none in the fixture.
    let mut h = checkout(FixtureBackend::demo_with_owned());
    click(&mut h, "Expand");
    click(&mut h, "Changes");
    wait_for(&mut h, "7 recent events");
    assert!(shown(&h, "none in the last hour"), "the Service has none");
}
