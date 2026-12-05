//! Wave 18: Reduce motion through the whole app, and the repaint rule
//! (`docs/plans/wave-18.md`, owner decision 3 and the repaint paragraph).
//! provenance: derived from owner decisions 3 (Follow system / Reduce / Full motion; reduced is
//! no sweep and a pulse at 10 fps; Follow system behaves as Full where the platform reports
//! nothing) and the repaint rule (33 ms while a skeleton is visible, none otherwise).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use crate::skeleton::{self, Motion};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, KeyVault, SettingsStore, Step};
use kubecortex_core::{ReduceMotion, Settings};
use std::time::Duration;

type H = Harness<'static, App>;

fn with(settings: Settings, backend: FixtureBackend) -> (H, Arc<SettingsStore>, Arc<TestClock>) {
    let store = Arc::new(SettingsStore::in_memory(settings));
    let clock = Arc::new(TestClock::default());
    let app = App::with_services(
        Arc::new(backend),
        clock.clone(),
        Arc::new(|| {}),
        Services {
            settings: Some(store.clone()),
            vault: Some(KeyVault::memory()),
            ..Services::default()
        },
    );
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    (h, store, clock)
}

fn motion_of(h: &H) -> Motion {
    skeleton::env(&h.ctx).motion
}

fn hanging_lab() -> FixtureBackend {
    crate::screens::tests::lab(vec![Step::Hang])
}

/// Opens the first context's Pods screen on a pods list that never answers.
fn waiting_on_pods(settings: Settings) -> (H, Arc<SettingsStore>) {
    let (mut h, store, _clock) = with(settings, hanging_lab());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    h.run_steps(3);
    (h, store)
}

#[test]
fn the_setting_picks_the_motion_and_follow_system_is_full_where_nothing_is_reported() {
    for (choice, motion) in [
        (ReduceMotion::Reduce, Motion::Pulse),
        (ReduceMotion::Full, Motion::Full),
        // The platform reports nothing (egui 0.36, winit 0.30): Follow system acts as Full.
        (ReduceMotion::FollowSystem, Motion::Full),
    ] {
        let (mut h, _store, _clock) = with(
            Settings {
                reduce_motion: choice,
                ..Settings::default()
            },
            hanging_lab(),
        );
        h.run_steps(3);
        assert_eq!(motion_of(&h), motion, "{choice:?}");
    }
}

#[test]
fn choosing_reduce_in_settings_is_saved_and_switches_to_the_pulse() {
    let (mut h, store, _clock) = with(Settings::default(), hanging_lab());
    assert_eq!(motion_of(&h), Motion::Full);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    h.get_by_label("Reduce").click();
    h.run_steps(3);
    assert_eq!(store.settings().reduce_motion, ReduceMotion::Reduce);
    assert_eq!(motion_of(&h), Motion::Pulse);
}

#[test]
fn a_visible_skeleton_repaints_at_33_ms_or_100_ms_in_the_pulse() {
    let (h, _store) = waiting_on_pods(Settings::default());
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(33))
    );
    let (h, _store) = waiting_on_pods(Settings {
        reduce_motion: ReduceMotion::Reduce,
        ..Settings::default()
    });
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(100))
    );
}

#[test]
fn no_skeleton_visible_means_no_animation_repaint() {
    let (mut h, _store, _clock) = with(Settings::default(), FixtureBackend::demo());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "live pods", |h| has_label(h, "Live, watching"));
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h.run_steps(3);
    assert_eq!(skeleton::requested_repaint(&h.ctx), None);
}

/// Opens the first context's Pods screen, reads one pod, then refreshes with the new read held
/// back: the rows stay and the freshness edge is the only thing that moves ("Reading again").
fn reading_again_on_pods(settings: Settings) -> H {
    let gate = kubecortex_api::Gate::new();
    let script = vec![
        Step::Until(gate.clone()),
        crate::screens::tests::rows(vec![crate::screens::tests::pod(
            "web", "web-1", "Running", 0,
        )]),
    ];
    let (mut h, _store, _clock) = with(settings, crate::screens::tests::lab(script));
    gate.open();
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "the pod", |h| {
        h.query_all_by_label_contains("web-1").next().is_some()
    });
    gate.close();
    h.key_press(egui::Key::F5);
    h.run_steps(3);
    h.get_by_label_contains("Reading again");
    h
}

#[test]
fn reading_again_moves_the_header_edge_and_asks_for_repaints_in_both_modes() {
    // provenance: derived from owner decision 3 (reduced motion is the slow pulse, not still) and
    // decision 2 (the header edge moves while connecting or reading again). With rows kept there
    // is no skeleton on screen, so the edge is the only thing asking for frames.
    let h = reading_again_on_pods(Settings::default());
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(33))
    );
    let h = reading_again_on_pods(Settings {
        reduce_motion: ReduceMotion::Reduce,
        ..Settings::default()
    });
    assert_eq!(
        skeleton::requested_repaint(&h.ctx),
        Some(Duration::from_millis(100)),
        "the pulse on the edge asks for 10 frames a second"
    );
}
