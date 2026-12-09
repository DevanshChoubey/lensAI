//! Wave 22 Y4 through the whole app: with the system's title bar gone, every screen must still let
//! the user move, resize and close the window, with the buttons at either end.
//!
//! provenance: derived from NOTES "Wave 22" Y4 (2026-12-01): "Window buttons at the top of the rail
//! ..., or at the right end of the bar. Empty space in the bar moves the window; double click
//! maximises; the edges resize it." macOS draws its own buttons, so the module is not built there.

use super::tests::{TestClock, has_label, wait_until};
use super::*;
use crate::shell::window_frame;
use egui::{Event, PointerButton, Pos2, Rect, ViewportCommand, ViewportId, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureAuthenticator, FixtureBackend, FixtureSignIn, SettingsStore};
use kubecortex_core::{Settings, WindowButtons};

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = vec2(1440.0, 900.0);
/// Empty space in the bar: right of two tabs, left of the namespace field. Changed in Wave 28 (was
/// x 760): derived: Wave 28 mock, owner approved 2026-12-06: the 72 px rail is gone, so the tabs,
/// drawn from the bar's left, end 72 px further left (the two tabs end near x 521, the bar starting
/// at the 232 px sidebar), while the field, drawn from the right, now starts near x 755, left of
/// the wider pill. x 640 lies between them.
const EMPTY: Pos2 = Pos2::new(640.0, 23.0);

/// The app drawn to the window's edges, as `eframe` draws it (kittest's own ui has a margin).
fn flush(app: App) -> H {
    Harness::builder().with_size(SIZE).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                let full = ui.ctx().viewport_rect();
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(full));
                ui.set_clip_rect(full);
                app.show(&mut ui);
            }
        },
        app,
    )
}

fn home(buttons: WindowButtons) -> H {
    let settings = Settings {
        window_buttons: buttons,
        ..Settings::default()
    };
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([FixtureSignIn::Accept]))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = flush(app);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h
}

fn cluster(buttons: WindowButtons) -> H {
    let mut h = home(buttons);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h
}

fn after(mut h: H, key: egui::Key) -> H {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(4);
    h
}

fn commands(h: &H) -> Vec<ViewportCommand> {
    h.output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or_else(Vec::new, |v| v.commands.clone())
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Closes with the window button, moves by the empty bar, and resizes by an edge.
fn check_frame(mut h: H, what: &str) {
    let window = Rect::from_min_size(Pos2::ZERO, SIZE);
    for name in ["Close", "Minimise", "Maximise"] {
        let rect = h.get_by_label(name).rect();
        assert!(window.contains_rect(rect), "{what}: {name} at {rect}");
        for (direction, zone, _) in window_frame::zones(window) {
            assert!(
                !zone.intersects(rect.shrink(0.5)),
                "{what}: {name} at {rect} is under the {direction:?} resize zone"
            );
        }
    }
    h.get_by_label("Close").click();
    h.step();
    assert!(
        commands(&h).contains(&ViewportCommand::Close),
        "{what}: Close does not close"
    );
    h.hover_at(EMPTY);
    h.run_steps(2);
    h.event(button(EMPTY, true));
    h.step();
    h.hover_at(EMPTY + vec2(12.0, 6.0));
    h.step();
    assert!(
        commands(&h).contains(&ViewportCommand::StartDrag),
        "{what}: the bar does not move the window"
    );
    h.event(button(EMPTY, false));
    h.run_steps(2);
    let edge = Pos2::new(1438.0, 400.0);
    h.hover_at(edge);
    h.run_steps(2);
    h.event(button(edge, true));
    h.step();
    assert!(
        commands(&h)
            .iter()
            .any(|c| matches!(c, ViewportCommand::BeginResize(_))),
        "{what}: the edge does not resize"
    );
}

#[test]
fn every_screen_can_be_moved_resized_and_closed_with_the_buttons_at_either_end() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        check_frame(home(buttons), &format!("Home, {buttons:?}"));
        check_frame(cluster(buttons), &format!("a cluster, {buttons:?}"));
        let settings = after(cluster(buttons), egui::Key::Comma);
        assert!(settings.query_all_by_label("Appearance").next().is_some());
        check_frame(settings, &format!("Settings, {buttons:?}"));
        let locked = after(cluster(buttons), egui::Key::L);
        assert!(has_label(&locked, "KubeCortex AI is locked"));
        check_frame(locked, &format!("the lock screen, {buttons:?}"));
    }
}

#[test]
fn the_window_that_says_why_the_app_cannot_start_can_be_moved_and_closed() {
    let mut h = flush(App::unavailable("no kubeconfig location"));
    h.run_steps(3);
    check_frame(h, "no backend");
}

// A cluster that asks for a sign-in again, and a kubeconfig with no contexts (first run): both are
// drawn inside the shell, so they have its frame.
#[test]
fn sign_in_and_first_run_have_the_frame_too() {
    let mut signed_out = home(WindowButtons::Left);
    signed_out.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num4);
    wait_until(&mut signed_out, "edge-lab signed out", |h| {
        has_label(h, "Signed out")
    });
    check_frame(signed_out, "signed out");
    let app = App::new(
        Arc::new(FixtureBackend::new(Vec::new())),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
    );
    let mut first = flush(app);
    wait_until(&mut first, "no contexts", |h| {
        has_label(h, "lists no contexts")
    });
    check_frame(first, "first run");
}
