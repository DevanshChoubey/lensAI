//! Helpers for driving the generic lists through the whole app, over the demo fixtures.
//!
//! provenance: the rows and words the tests expect are the mock's (`KINDS` and `kindDetail` in
//! `design/mock/index.html`), which the demo fixture repeats; each test says which.

use crate::app::App;
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;

pub(in crate::screens) type H = Harness<'static, App>;

/// A wide window, so the list and its detail panel sit side by side.
pub(in crate::screens) const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The demo fixtures with the app open on `context` (Alt+N: 2 is staging-eu, 3 is prod-payments).
pub(in crate::screens) fn open(backend: FixtureBackend, alt: egui::Key) -> H {
    let (mut h, _clock) = harness_sized(backend, WIDE);
    open_context(&mut h, alt);
    h
}

/// Opens the context bound to `alt` and waits for its namespaces line.
pub(in crate::screens) fn open_context(h: &mut H, alt: egui::Key) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, alt);
    wait_until(h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
            || has_label(h, "Partial list")
            || has_label(h, "You cannot list")
    });
}

/// Clicks the sidebar entry `title`. The sidebar scrolls, so the entry is brought into view first.
pub(in crate::screens) fn go(h: &mut H, title: &str) {
    {
        let entries: Vec<_> = h.get_all_by_label(title).collect();
        let entry = if title == "Custom resources" {
            entries.last()
        } else {
            entries.first()
        };
        entry.expect("a sidebar entry").scroll_to_me();
    }
    h.run_steps(3);
    let entries: Vec<_> = h.get_all_by_label(title).collect();
    let entry = if title == "Custom resources" {
        entries.last()
    } else {
        entries.first()
    };
    entry.expect("a sidebar entry").click();
    h.run_steps(2);
}

/// Waits for text some node contains.
pub(in crate::screens) fn see(h: &mut H, text: &str) {
    wait_until(h, text, |h| shown(h, text));
}

/// Whether some node's label contains `text` (`has_label` panics when two nodes match, and a
/// name can be the start of another: `fraud-score` and `fraud-score-headless`).
pub(in crate::screens) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}
