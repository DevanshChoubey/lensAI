//! The chrome through the whole app, over the demo fixtures (Wave 19 U9, U11, U18, U21).
//! provenance: derived from design/mock/NOTES.md rows U9, U11, U18, U21 and the mock's
//! "Wave 19" block; the demo's `staging-eu` holds 17 pods (observed in the existing app tests,
//! "Live, watching 17 pods").

use crate::app::tests::{harness_sized, has_label, wait_until};
use egui_kittest::kittest::Queryable;
use kubecortex_api::FixtureBackend;

const SIZE: egui::Vec2 = egui::vec2(1100.0, 700.0);

fn staging_pods() -> egui_kittest::Harness<'static, crate::app::App> {
    let (mut h, _clock) = harness_sized(FixtureBackend::demo(), SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h.run_steps(4);
    h
}

// U9: the Pods entry carries a neutral total from the same list the screen shows, a red count of
// what is bad, and says what each counts. derived: the staging demo's 17 pods, by hand: 12 run
// with every container ready; ImagePullBackOff, two CrashLoopBackOff and the node-exporter that
// runs but is not ready are failing (4); the Pending one is waiting (1). That is the mock's
// "Pods 15 4 (3 failing, 1 pending)" at this list's size.
#[test]
fn the_pods_entry_shows_the_lists_total_and_says_what_it_counts() {
    let h = staging_pods();
    h.get_by_label("17 pods in the namespaces shown, 5 not ready (4 failing, 1 pending)");
}

// U9: Nodes and Events get their red counts from the same lists. derived: the staging demo has
// four nodes and the one whose kubelet stopped posting (Ready Unknown) is not ready, the mock's
// "Nodes 4 1"; its events list has five events, three of type Warning.
#[test]
fn the_nodes_and_events_entries_show_red_counts_with_their_words() {
    let mut h = staging_pods();
    h.get_by_label("4 nodes, 1 not ready");
    h.get_all_by_label("Events")
        .next()
        .expect("an Events entry")
        .click();
    wait_until(&mut h, "the events list", |h| {
        has_label(h, "5 events, 3 warnings")
    });
}

// U11, changed after the PR 56 review (was `home_has_no_cluster_sidebar`, which found no card).
// derived: owner, 2026-12-06, PR 56 review: with no context open the sidebar is shown, with the
// "No cluster open" card.
#[test]
fn home_shows_the_sidebar_with_the_no_cluster_card() {
    let (mut h, _clock) = harness_sized(FixtureBackend::demo(), SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.get_by_label("Switch context (C)");
    h.get_by_label("No cluster open");
}

// U18: Settings' status bar says how fresh the connection is. Changed after the PR 56 review (was
// `settings_drops_the_sidebar_and_the_status_bar_says_the_connection`, which found no card on
// Settings). derived: owner, 2026-12-06, PR 56 review: Settings keeps the sidebar and its card.
#[test]
fn settings_keeps_the_sidebar_and_the_status_bar_says_the_connection() {
    let mut h = staging_pods();
    h.get_by_label("Switch context (C)");
    assert!(
        h.query_by_label("Connection: Live").is_none(),
        "the Pods header already says it"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(4);
    h.get_by_label("Switch context (C)");
    h.get_by_label("Connection: Live");
}

// U21: Ctrl+B folds the sidebar to icons and back, through the app's key handling.
#[test]
fn ctrl_b_folds_the_sidebar_to_icons_and_back() {
    let mut h = staging_pods();
    h.get_by_label("Sidebar: icons only");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
    h.run_steps(4);
    h.get_by_label("Sidebar: show labels");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
    h.run_steps(4);
    h.get_by_label("Sidebar: icons only");
}
