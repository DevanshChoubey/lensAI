//! The palette and the keymap through the whole app, over `FixtureBackend` (rule E4).
//!
//! provenance: derived from `design/mock/index.html` (`openPalette`, `.keymap`, `.status .keys`)
//! and the wave-3 plan task O. Names are the demo fixtures' (`staging-eu`, pod
//! `payments-gateway-66b4d7c8f-lm5sd`, deployment `checkout-api`), which kubecortex-api's `demo*.rs`
//! states; no number here comes from the engine's output.

use crate::app::App;
use crate::app::tests::{harness_sized, wait_until};
use crate::keymap::{HintOn, hints};
use egui::{Key, Modifiers};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::FixtureBackend;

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
        has_label(h, "Live, watching 17 pods")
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

/// Text only the screen `title` shows: its placeholder until its task lands, then a line of the
/// built screen (task L built Deployments, task M Nodes, task N Events and Problems; the demo's staging-eu
/// has six deployments, kubecortex-api `demo_workloads.rs`).
fn marker(title: &str) -> String {
    match title {
        "Deployments" => "Live, watching 6 deployments".to_owned(),
        "Nodes" => "Live, watching 4 nodes".to_owned(),
        "Events" => EVENTS.to_owned(),
        "Problems" => "Everything in this cluster that is failing or stuck".to_owned(),
        // Wave 4 task T: the Overview is built; "Needs attention" is its panel, shown nowhere else
        // (the placeholder said "arrives in this wave").
        "Overview" => "Needs attention".to_owned(),
        // Wave 4 task Q: the row counts are the mock's `KINDS` (`design/mock/index.html`), which
        // the fixture's staging-eu repeats.
        "StatefulSets" => "Live, watching 2 statefulsets".to_owned(),
        "DaemonSets" => "Live, watching 2 daemonsets".to_owned(),
        "Jobs" => "Live, watching 4 jobs".to_owned(),
        "CronJobs" => "Live, watching 2 cronjobs".to_owned(),
        "Services" => "Live, watching 4 services".to_owned(),
        "Ingresses" => "Live, watching 3 ingresses".to_owned(),
        "Network policies" => "Live, watching 3 network policies".to_owned(),
        "ConfigMaps" => "Live, watching 3 configmaps".to_owned(),
        "Autoscalers" => "Live, watching 2 autoscalers".to_owned(),
        "Volume claims" => "Live, watching 3 volume claims".to_owned(),
        "Volumes" => "Live, watching 2 volumes".to_owned(),
        "Storage classes" => "Live, watching 2 storage classes".to_owned(),
        "Service accounts" => "Live, watching 3 service accounts".to_owned(),
        "Roles and bindings" => "Live, watching 3 roles and bindings".to_owned(),
        // Wave 4 task R: the Secrets screen always ends its list with this note.
        "Secrets" => "Values stay hidden until you reveal them".to_owned(),
        // Wave 4 task S: the screen is built; staging-eu's discovery has 12 kinds in 6 groups.
        "Custom resources" => "12 kinds in 6 API groups".to_owned(),
        other => format!("{other} arrives in this wave"),
    }
}

/// The heading of the Events screen's Reasons panel: shown only on Events.
const EVENTS: &str = "Reasons";

#[test]
fn every_new_nav_entry_opens_its_screen() {
    // derived: wave-3 plan tasks O and N: each entry opens its screen, or its placeholder
    // while the screen is not built.
    for title in [
        "Deployments",
        "Nodes",
        "Events",
        "Problems",
        "Overview",
        "Secrets",
        "Custom resources",
        "StatefulSets",
        "DaemonSets",
        "Jobs",
        "CronJobs",
        "Services",
        "Ingresses",
        "Network policies",
        "ConfigMaps",
        "Autoscalers",
        "Volume claims",
        "Volumes",
        "Storage classes",
        "Service accounts",
        "Roles and bindings",
    ] {
        let mut h = staging();
        // The group header "Custom resources" comes before the entry of the same name.
        let entries: Vec<_> = h.get_all_by_label(title).collect();
        let entry = if title == "Custom resources" {
            entries.last()
        } else {
            entries.first()
        };
        // The sidebar scrolls: the lower entries start out of view.
        entry.expect("a sidebar entry").scroll_to_me();
        h.run_steps(3);
        let entries: Vec<_> = h.get_all_by_label(title).collect();
        let entry = if title == "Custom resources" {
            entries.last()
        } else {
            entries.first()
        };
        entry.expect("a sidebar entry").click();
        wait_until(&mut h, title, |h| has_label(h, &marker(title)));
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
    wait_until(&mut h, "the detail", |h| has_label(h, "Esc: Back"));
    assert!(h.query_by_label("for commands").is_none());
}

#[test]
fn enter_on_a_screen_navigates() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "events");
    h.key_press(Key::Enter);
    wait_until(&mut h, "events", |h| has_label(h, EVENTS));
}

#[test]
fn enter_on_a_context_switches_to_it() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "Switch to edge-lab");
    h.key_press(Key::Enter);
    // Changed in Wave 28 (the rail's tile said it); derived: Wave 28 mock, owner approved
    // 2026-12-06: the switcher's row says it.
    crate::app::tests::wait_ring(&mut h, "edge-lab", "signed out");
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
                h.query_all_by_label(binding.display).next().is_some(),
                "{} has no key cap",
                binding.display
            );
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
        h.query_by_label(&format!("{}: {}", b.display, b.word(HintOn::Pods)))
            .is_some()
            && !hints(HintOn::Home).any(|hb| hb.display == b.display && hb.short == b.short)
    });
    assert!(!home_has_row_keys);
    // Wave 19 U24: the Pods bar lists only keys that act now. With rows and none selected: Rows,
    // Filter and Keys (design/mock/index.html, "U10, U24"); Enter, Esc, Logs and Delete wait for
    // a selection.
    let h = staging();
    for chip in ["↑ ↓: Rows", "/: Filter", "?: Keys"] {
        h.get_by_label(chip);
    }
    for chip in ["Enter: Expand", "Esc: Close", "L: Logs", "Del: Delete"] {
        assert!(h.query_by_label(chip).is_none(), "{chip}");
    }
}

/// The overlay, the Events screen and the confirmation: what a stray key would open.
fn nothing_opened(h: &AppHarness) -> bool {
    h.query_by_label("Keyboard map").is_none()
        && !has_label(h, EVENTS)
        && h.query_by_label("Delete pod?").is_none()
}

#[test]
fn a_go_key_navigates_when_nothing_has_the_keyboard() {
    // The positive control for the two tests below: `E` is the Go key for Events.
    let mut h = staging();
    h.key_press(Key::E);
    wait_until(&mut h, "events", |h| has_label(h, EVENTS));
}

#[test]
fn no_binding_fires_while_typing_in_the_palette() {
    let mut h = staging();
    h.get_by_label(GATEWAY).click();
    h.run_steps(2);
    ctrl_k(&mut h);
    // `?`, `E`, `L` and Delete are bindings elsewhere; with the query focused they are text.
    for key in [Key::Questionmark, Key::E, Key::L, Key::Delete] {
        h.key_press(key);
        h.run_steps(3);
    }
    assert!(nothing_opened(&h));
    h.get_by_label("for commands");
}

#[test]
fn no_binding_fires_while_typing_in_a_filter() {
    let mut h = staging();
    h.get_by_label(GATEWAY).click();
    h.get_by_role(egui::accesskit::Role::TextInput).click();
    h.run_steps(2);
    for key in [Key::Questionmark, Key::E, Key::L, Key::Delete] {
        h.key_press(key);
        h.run_steps(3);
    }
    assert!(nothing_opened(&h));
}

#[test]
fn down_and_enter_open_a_pod_in_the_list() {
    let mut h = staging();
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    wait_until(&mut h, "a detail", |h| has_label(h, "Esc: Back"));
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

#[test]
fn the_switch_context_command_opens_that_context() {
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, ">switch context 4");
    h.key_press(Key::Enter);
    // Changed in Wave 28 (the rail's tiles said these); derived: Wave 28 mock, owner approved
    // 2026-12-06: the switcher's rows do.
    crate::app::tests::wait_ring(&mut h, "edge-lab", "signed out");
    // Wave 21 X5: staging-eu is out of view and keeps watching for ten minutes; edge-lab is the
    // context on show (its group's label says so).
    h.get_by_label("Cluster edge-lab, 1 tab");
    assert!(crate::app::tests::ring_says(&mut h, "staging-eu", "live"));
}

#[test]
fn the_logs_command_opens_the_logs_tab_of_the_selected_pod() {
    let mut h = staging();
    h.get_by_label(GATEWAY).click();
    h.run_steps(2);
    ctrl_k(&mut h);
    type_text(&mut h, ">logs");
    h.key_press(Key::Enter);
    wait_until(&mut h, "the logs tab", |h| {
        // Only the Logs tab shows the end of a stream.
        has_label(h, "Stream ended")
    });
}

#[test]
fn commands_that_cannot_run_are_listed_last() {
    // derived: with no pod selected, "Delete selected pod" and "Open logs of selected pod" are
    // unavailable; the first row must be one that Enter can run.
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, ">");
    let rows = rows(&h);
    let at = |label: &str| rows.iter().position(|r| r == label).expect("listed");
    let last_available = at("Toggle theme").max(at("Switch context 4: edge-lab"));
    assert!(at("Delete selected pod") > last_available);
    assert!(at("Open logs of selected pod") > last_available);
    assert!(at("Switch context 2: staging-eu") > last_available);
    assert!(at("Show keyboard map") < at("Delete selected pod"));
}

#[test]
fn a_match_in_the_name_outranks_a_match_only_in_the_namespace() {
    // derived: the mock lists the payments-gateway objects for "pay" before fraud-score-1, whose
    // name has no "pay" in it (only its namespace, payments, does).
    let mut h = staging();
    ctrl_k(&mut h);
    type_text(&mut h, "pay");
    let rows = rows(&h);
    let at = |label: &str| rows.iter().position(|r| r == label).expect("listed");
    let fraud = at("fraud-score-1");
    assert!(at("payments-gateway") < fraud);
    assert!(at("payments-gateway-66b4d7c8f-lm5sd") < fraud);
    assert!(at("payments-gateway-66b4d7c8f-x2v9p") < fraud);
}

#[test]
fn the_go_to_row_and_the_search_box_open_the_palette_and_show_the_key() {
    for target in ["Go to", "Search pods, kinds, commands"] {
        let mut h = staging();
        h.get_all_by_label_contains(target)
            .next()
            .expect("the entry")
            .click();
        h.run_steps(3);
        h.get_by_label("for commands");
    }
}

#[test]
fn a_pod_link_on_events_opens_the_pod_detail() {
    // derived: wave-3 plan task N: an event's involved pod is a link to that pod's detail. The
    // demo's staging-eu events name `Pod/fraud-score-1` in payments (kubecortex-api demo fixtures).
    let mut h = staging();
    h.key_press(Key::E);
    wait_until(&mut h, "events", |h| has_label(h, EVENTS));
    h.get_all_by_label("Pod/fraud-score-1")
        .next()
        .expect("the involved pod's link")
        .click();
    wait_until(&mut h, "the detail", |h| has_label(h, "Esc: Back"));
    assert!(has_label(&h, "fraud-score-1"));
}

#[test]
fn the_hint_bar_of_deployments_and_nodes_shows_their_keys() {
    // derived: wave-3 close-out item 3; the chips are `display: short` of the table's rows.
    for (entry, on) in [
        ("Deployments", HintOn::Deployments),
        ("Nodes", HintOn::Nodes),
    ] {
        let mut h = staging();
        h.get_all_by_label(entry)
            .next()
            .expect("a sidebar entry")
            .click();
        h.run_steps(6);
        let chips: Vec<_> = hints(on).collect();
        assert!(!chips.is_empty());
        for binding in chips {
            h.get_by_label(&format!("{}: {}", binding.display, binding.short));
        }
    }
}
