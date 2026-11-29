//! The palette and the keymap through the whole app, over `FixtureBackend` (rule E4).
//!
//! provenance: derived from `design/mock/index.html` (`openPalette`, `.keymap`, `.status .keys`)
//! and the wave-3 plan task O. Names are the demo fixtures' (`staging-eu`, pod
//! `payments-gateway-66b4d7c8f-lm5sd`, deployment `checkout-api`), which lens-api's `demo*.rs`
//! states; no number here comes from the engine's output.

use crate::app::App;
use crate::app::tests::{harness_sized, wait_until};
use crate::keymap::{HintOn, hints};
use egui::{Key, Modifiers};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use lens_api::FixtureBackend;

type AppHarness = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";

/// True when any node's label contains `text`. (`has_label` panics on two matches; the pod table
/// and the palette can both name a pod.)
fn has_label(h: &AppHarness, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The labels of the palette's rows, in order: they are the only buttons named by their entry.
fn rows(h: &AppHarness) -> Vec<String> {
    h.query_all_by_role(egui::accesskit::Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

fn opened() -> AppHarness {
    let (mut h, _clock) = harness_sized(FixtureBackend::demo(), WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h
}

fn staging() -> AppHarness {
    let mut h = opened();
    h.key_press_modifiers(Modifiers::ALT, Key::Num2);
    wait_until(&mut h, "namespaces", |h| has_label(h, "Live, watching"));
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 8 pods")
    });
    // The bottom bar follows the screen one frame later.
    h.run_steps(4);
    h
}

fn ctrl_k(h: &mut AppHarness) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(3);
}

fn type_text(h: &mut AppHarness, text: &str) {
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(3);
}

#[test]
fn every_new_nav_entry_opens_its_placeholder() {
    // derived: wave-3 plan task O: each entry opens "<Screen> arrives in this wave".
    for title in ["Deployments", "Nodes", "Events", "Problems"] {
        let mut h = staging();
        h.get_all_by_label(title)
            .next()
            .expect("a sidebar entry")
            .click();
        wait_until(&mut h, title, |h| {
            has_label(h, &format!("{title} arrives in this wave"))
        });
    }
}

#[test]
fn ctrl_k_opens_typing_filters_and_escape_closes() {
    let mut h = staging();
    ctrl_k(&mut h);
    h.get_by_label("for commands");
    type_text(&mut h, "gateway");
    assert!(rows(&h).iter().any(|r| r == GATEWAY));
    assert!(!rows(&h).iter().any(|r| r == "Toggle theme"));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("for commands").is_none());
}

#[test]
fn enter_on_a_pod_opens_its_detail() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "payments-gateway-66b4d7c8f-lm5sd");
    h.key_press(Key::Enter);
    wait_until(&mut h, "the detail", |h| has_label(h, "CrashLoopBackOff"));
    assert!(h.query_by_label("for commands").is_none());
}

#[test]
fn enter_on_a_screen_navigates() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "events");
    h.key_press(Key::Enter);
    wait_until(&mut h, "events", |h| {
        has_label(h, "Events arrives in this wave")
    });
}

#[test]
fn enter_on_a_context_switches_to_it() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "Switch to edge-lab");
    h.key_press(Key::Enter);
    wait_until(&mut h, "edge-lab", |h| has_label(h, "edge-lab"));
    h.run_steps(3);
    assert!(h.query_by_label("for commands").is_none());
}

#[test]
fn a_greater_than_switches_to_commands() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, ">");
    let rows = rows(&h);
    for want in [
        "Toggle theme",
        "Show keyboard map",
        "Switch context 1: kind-dev",
    ] {
        assert!(rows.iter().any(|r| r == want), "{want} is not listed");
    }
    assert!(!rows.iter().any(|r| r == GATEWAY));
}

#[test]
fn the_toggle_theme_command_flips_the_theme() {
    let mut h = staging();
    let before = h.ctx.global_style().visuals.dark_mode;
    ctrl_k(&mut h);
    type_text(&mut h, ">toggle");
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_ne!(before, h.ctx.global_style().visuals.dark_mode);
}

#[test]
fn the_delete_command_opens_the_confirmation_and_deletes_nothing() {
    let mut h = staging();
    h.get_by_label(GATEWAY).click();
    h.run_steps(2);
    ctrl_k(&mut h);
    type_text(&mut h, ">delete");
    h.key_press(Key::Enter);
    h.run_steps(4);
    h.get_by_label("Delete pod?");
    // The pod is still listed: nothing ran until the human confirms (AI proposes, human confirms).
    assert!(has_label(&h, GATEWAY));
}

#[test]
fn the_pod_commands_say_why_they_are_unavailable_with_no_pod_selected() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, ">delete");
    assert!(
        h.get_by_label("Delete selected pod")
            .accesskit_node()
            .is_disabled(),
        "no pod is selected, so the command cannot run"
    );
}

#[test]
fn the_question_mark_lists_every_listed_binding() {
    let mut h = staging();
    h.key_press(Key::Questionmark);
    h.run_steps(3);
    h.get_by_label("Keyboard map");
    for group in crate::keymap::Group::ALL {
        h.get_by_label(group.title());
        for binding in crate::keymap::listed(group) {
            assert!(
                h.query_all_by_label(binding.label).next().is_some(),
                "{} is not listed",
                binding.label
            );
        }
    }
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Keyboard map").is_none());
}

#[test]
fn the_hint_bar_changes_with_the_screen() {
    let h = opened();
    for binding in hints(HintOn::Home) {
        h.get_by_label(&format!("{}: {}", binding.display, binding.short));
    }
    let home_has_row_keys = hints(HintOn::Pods).any(|b| {
        h.query_by_label(&format!("{}: {}", b.display, b.short))
            .is_some()
            && !hints(HintOn::Home).any(|hb| hb.display == b.display && hb.short == b.short)
    });
    assert!(!home_has_row_keys);
    let h = staging();
    for binding in hints(HintOn::Pods) {
        h.get_by_label(&format!("{}: {}", binding.display, binding.short));
    }
}

#[test]
fn no_binding_fires_while_typing_in_the_palette() {
    let mut h = staging();
    ctrl_k(&mut h);
    // `?`, `l`, `p` and `/` are bindings elsewhere; typed into the query they are only text.
    type_text(&mut h, "l?p");
    assert!(h.query_by_label("Keyboard map").is_none());
    h.get_by_label("for commands");
}

#[test]
fn no_binding_fires_while_typing_in_a_filter() {
    let mut h = staging();
    h.get_by_role(egui::accesskit::Role::TextInput).click();
    h.run_steps(2);
    type_text(&mut h, "?");
    assert!(h.query_by_label("Keyboard map").is_none());
}

#[test]
fn down_and_enter_open_a_pod_in_the_list() {
    let mut h = staging();
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_until(&mut h, "a detail", |h| has_label(h, "Back"));
}

#[test]
fn results_are_the_same_every_time() {
    // A7: score, then name; two runs list the same order.
    let order = || {
        let mut h = staging();
        ctrl_k(&mut h);
        type_text(&mut h, "pay");
        h.query_all_by_role(egui::accesskit::Role::Button)
            .filter_map(|n| n.accesskit_node().label())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(), order());
}
