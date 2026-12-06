//! What the Wave 30 app tests share: a harness over a backend, the Go to palette, clicks.

use super::super::tests::{TestClock, harness_over, wait_until};
use super::super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;

pub(super) type H = Harness<'static, App>;

/// Tall enough for every row of the demo's list under the tiles.
pub(super) const TALL: egui::Vec2 = egui::vec2(1600.0, 1700.0);

pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The app over `backend` in a window of `size`, with the context of `key` (Alt+`key`) open.
pub(super) fn opened(backend: FixtureBackend, size: egui::Vec2, key: egui::Key) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, size);
    wait_until(&mut h, "the context list", |h| {
        super::super::tests::has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the context", |h| {
        super::super::tests::has_label(h, "Live, watching")
    });
    h
}

/// Opens `screen` through the Go to palette (the sidebar is taller than the window).
pub(super) fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Clicks the last widget labelled exactly `text`.
pub(super) fn click(h: &mut H, text: &str) {
    h.get_all_by_label(text)
        .next_back()
        .expect("the widget")
        .click();
    h.run_steps(4);
}

/// Clicks the first widget whose label contains `text`.
pub(super) fn click_containing(h: &mut H, text: &str) {
    h.query_all_by_label_contains(text)
        .next()
        .expect("the widget")
        .click();
    h.run_steps(4);
}

/// Waits until `text` is shown.
pub(super) fn wait_for(h: &mut H, text: &str) {
    wait_until(h, text, |h| shown(h, text));
}
