//! Wave 21 through the whole app over the demo fixtures: sessions of the contexts out of view
//! (X5) and the strip's groups following the app (X1 to X3). provenance: derived from
//! `design/mock/NOTES.md` "Wave 21" (2026-12-01), owner decision 2 ("pause after 10 minutes
//! unviewed"), and the mock's `switchCtx`. Times are the test clock's: 600 s is 10 minutes.

use super::session::PAUSE_AFTER;
use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;

type H = Harness<'static, App>;

fn id(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn running(h: &H) -> &Running {
    match &h.state().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(message) => panic!("the app is unavailable: {message}"),
    }
}

/// The demo app with staging-eu on show (Alt+2), then prod-payments (Alt+3).
fn staging_then_prod() -> (H, Arc<TestClock>) {
    let clock = Arc::new(TestClock::default());
    let app = App::new(
        Arc::new(FixtureBackend::demo()),
        clock.clone(),
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num3);
    wait_until(&mut h, "prod on show", |h| {
        running(h).current == Some(id("prod-payments"))
    });
    h.run_steps(3);
    (h, clock)
}

fn is_dropped(h: &H, context: &str) -> bool {
    !running(h).parked_ids().contains(&id(context))
}

// X1, X3: leaving a context keeps its tabs, in a group of their own; the new context opens its
// Overview in a new group after it.
#[test]
fn tabs_of_both_contexts_stay_open_in_groups() {
    let (h, _clock) = staging_then_prod();
    let shell = &running(&h).shell;
    assert_eq!(
        shell.tab_contexts(),
        vec![id("staging-eu"), id("prod-payments")]
    );
    assert_eq!(
        shell.tabs_in(&id("staging-eu")),
        vec![NavItem::Namespaces, NavItem::Pods]
    );
    assert_eq!(shell.tabs(), vec![NavItem::Overview]);
    h.get_by_label("Cluster staging-eu, 2 tabs");
    h.get_by_label("Cluster prod-payments, 1 tab");
}

// X5: the context left keeps watching for ten minutes, so its ring says live, not "last seen".
#[test]
fn a_context_out_of_view_keeps_its_watches_for_ten_minutes() {
    let (mut h, clock) = staging_then_prod();
    assert_eq!(running(&h).parked_ids(), vec![id("staging-eu")]);
    let parked = &running(&h).parked[&id("staging-eu")].session;
    assert!(parked.pods.is_some() && parked.namespaces.is_some());
    assert_eq!(running(&h).last_seen[&id("staging-eu")].note, "live");
    // 599 s: one second short.
    clock.advance(PAUSE_AFTER.as_secs() - 1);
    h.run_steps(3);
    assert!(!is_dropped(&h, "staging-eu"));
    assert_eq!(running(&h).last_seen[&id("staging-eu")].note, "live");
    h.get_by_label("Cluster staging-eu, 2 tabs");
}

// X5: at ten minutes the session is dropped (its watches stop); the label says "paused" and the
// ring says when it was last seen, never "live".
#[test]
fn after_ten_minutes_unviewed_the_context_is_paused() {
    let (mut h, clock) = staging_then_prod();
    clock.advance(PAUSE_AFTER.as_secs());
    h.run_steps(3);
    assert!(is_dropped(&h, "staging-eu"));
    let note = running(&h).last_seen[&id("staging-eu")].note.clone();
    assert!(note.starts_with("last seen live at "), "{note}");
    assert!(running(&h).paused_since.contains_key(&id("staging-eu")));
    h.get_by_label("Cluster staging-eu, 2 tabs, watches paused");
    // Its tabs are still there; nothing closed.
    assert_eq!(
        running(&h).shell.tabs_in(&id("staging-eu")),
        vec![NavItem::Namespaces, NavItem::Pods]
    );
    // The context on show is never paused.
    h.get_by_label("Cluster prod-payments, 1 tab");
}

// X5: opening a tab of a paused context starts its watches again.
#[test]
fn opening_a_paused_contexts_tab_resumes_its_watches() {
    let (mut h, clock) = staging_then_prod();
    clock.advance(PAUSE_AFTER.as_secs());
    h.run_steps(3);
    h.get_by_label("Pods tab on staging-eu").click();
    wait_until(&mut h, "staging on show", |h| {
        running(h).current == Some(id("staging-eu"))
    });
    h.run_steps(3);
    let r = running(&h);
    assert!(r.pods.is_some() && r.namespaces.is_some());
    assert_eq!(r.shell.current(), NavItem::Pods);
    assert_eq!(r.parked_ids(), vec![id("prod-payments")]);
    assert!(!r.paused_since.contains_key(&id("staging-eu")));
    assert!(
        r.namespaces_started
            .is_some_and(|at| at > clock_start(&clock)),
        "a new watch was started"
    );
}

fn clock_start(clock: &TestClock) -> SystemTime {
    use kubecortex_core::Clock;
    clock.now() - PAUSE_AFTER
}

// X2, X5: coming back inside the ten minutes takes the same session back; nothing restarts.
#[test]
fn coming_back_within_ten_minutes_keeps_the_same_watches() {
    let (mut h, clock) = staging_then_prod();
    let started = running(&h).parked[&id("staging-eu")]
        .session
        .pods_started
        .expect("the pods watch was started");
    clock.advance(300);
    h.run_steps(2);
    h.get_by_label("Namespaces tab on staging-eu").click();
    wait_until(&mut h, "staging on show", |h| {
        running(h).current == Some(id("staging-eu"))
    });
    h.run_steps(3);
    let r = running(&h);
    assert_eq!(r.pods_started, Some(started));
    assert_eq!(r.shell.current(), NavItem::Namespaces);
    assert_eq!(r.parked_ids(), vec![id("prod-payments")]);
}

// Closing a context's last tab drops its session.
#[test]
fn closing_the_last_tab_of_a_context_drops_its_session() {
    let (mut h, _clock) = staging_then_prod();
    h.get_by_label("Cluster staging-eu, 2 tabs")
        .click_button(egui::PointerButton::Secondary);
    h.run_steps(2);
    h.get_by_label_contains("Close all staging-eu tabs").click();
    h.run_steps(4);
    assert!(is_dropped(&h, "staging-eu"));
    assert!(!running(&h).shell.has_tabs_in(&id("staging-eu")));
}
