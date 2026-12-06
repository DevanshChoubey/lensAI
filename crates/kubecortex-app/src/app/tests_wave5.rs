//! The Wave 5 wiring driven through the whole app over the demo fixtures: `Y`, `Ctrl+J`, `F`,
//! the two new sidebar entries, the palette commands and the placeholder bodies.
//! provenance: derived from docs/plans/wave-5.md ("kubecortex-app wiring") and the mock's keyboard map
//! and Port forwards screen (`design/mock/index.html`: `FORWARDS`, `openKeymap`).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::FixtureBackend;
use kubecortex_core::TerminalKind;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The demo with staging-eu open and the mock's three port forwards.
fn staging() -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_demo_forwards();
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h
}

fn go(h: &mut H, title: &str) {
    let entry = h.get_all_by_label(title).next().expect("a sidebar entry");
    entry.scroll_to_me();
    h.run_steps(3);
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .click();
    h.run_steps(2);
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Whether the Edit YAML screen is on show: its title is the only label that is exactly "Edit
/// YAML" (the palette's command is "Edit YAML of selected object").
/// Task V replaced the step-0 placeholder these tests used to look for ("The editor arrives
/// with its task") with the real screen; what they pin (open on Y, closed on Esc, a screen
/// change or a context switch, never for Secrets) is unchanged.
fn editor_open(h: &H) -> bool {
    h.query_all_by_label("Edit YAML").next().is_some()
}

#[test]
fn f_opens_port_forwards_with_the_mocks_three_rows() {
    // derived: the mock's FORWARDS: svc/checkout-api on 127.0.0.1:8080 and pod/fraud-score-0 on
    // 127.0.0.1:9100 are Active; svc/metrics-relay on 9090 is "Reconnecting, pod restarted".
    let mut h = staging();
    h.key_press(egui::Key::F);
    h.run_steps(3);
    for text in [
        "svc/checkout-api",
        "pod/fraud-score-0",
        "svc/metrics-relay",
        "127.0.0.1:8080",
        "127.0.0.1:9100",
        "Reconnecting, pod restarted",
        "Forwards listen on 127.0.0.1 only",
    ] {
        assert!(shown(&h, text), "{text} is not on the screen");
    }
    // Changed from "not listening" (docs/interface-requests.md, row Y): the reconnecting forward
    // keeps its local port, and the engine now says so (`ForwardSummary::held_local`). Observed
    // in design/mock/index.html FORWARDS: svc/metrics-relay, local "127.0.0.1:9090", reconnecting.
    assert!(shown(&h, "127.0.0.1:9090"));
    assert!(!shown(&h, "not listening"));
}

#[test]
fn f_does_nothing_while_a_filter_has_the_keyboard() {
    // derived: the keymap's rule that keys without a modifier wait for a text field.
    let mut h = staging();
    go(&mut h, "Pods");
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run_steps(2);
    h.key_press(egui::Key::F);
    h.run_steps(3);
    assert!(!shown(&h, "Forwards listen on 127.0.0.1 only"));
}

#[test]
fn the_sidebar_opens_port_forwards_and_terminals() {
    let mut h = staging();
    go(&mut h, "Port forwards");
    assert!(shown(&h, "svc/checkout-api"));
    go(&mut h, "Terminals");
    h.get_by_label("No terminals are open.");
}

#[test]
fn a_terminal_session_is_listed_on_the_terminals_screen_and_in_the_dock() {
    let mut h = staging();
    let kind = TerminalKind::PodExec {
        target: kubecortex_core::ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("checkout".to_owned()),
            kind: kubecortex_core::ResourceKind::Pod,
            name: "checkout-api-7d9f8c6b5-2xkqp".to_owned(),
        },
        container: "checkout-api".to_owned(),
        command: vec!["sh".to_owned()],
    };
    {
        let app = h.state_mut();
        let Mode::Running(running) = &mut app.mode else {
            panic!("the app is running");
        };
        running
            .w5
            .open_terminal(&running.api, &kind, SystemTime::UNIX_EPOCH);
    }
    go(&mut h, "Terminals");
    wait_until(&mut h, "the session", |h| {
        shown(h, "sh: checkout-api-7d9f8c6b5-2xkqp")
    });
    // Task W replaced the step-0 placeholder ("The dock arrives with its task") with the real
    // dock: opening a session shows the dock, whose tab carries the session's title.
    assert!(shown(&h, "Hide terminal"), "a new session shows the dock");
    assert!(
        h.query_all_by_label_contains("sh: checkout-api-7d9f8c6b5-2xkqp")
            .count()
            >= 2,
        "the session is listed on the screen and in the dock"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "Show terminal"));
    assert!(
        shown(&h, "sh: checkout-api-7d9f8c6b5-2xkqp"),
        "the strip keeps its tabs while the dock is hidden"
    );
}

#[test]
fn ctrl_j_shows_and_hides_the_dock_even_from_a_text_field() {
    // derived: the mock's `Ctrl+J Terminal dock`; chords fire while a text field has the keyboard.
    let mut h = staging();
    // Task W: the placeholder text is gone; the dock's strip says what Ctrl+J will do.
    assert!(shown(&h, "Show terminal"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "Hide terminal"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "Show terminal"));
}

#[test]
fn y_opens_edit_yaml_for_the_selected_deployment_and_esc_closes_it() {
    let mut h = staging();
    go(&mut h, "Deployments");
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    // Nothing is selected: Y opens nothing.
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(!editor_open(&h));
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    h.get_by_label("Edit YAML");
    assert!(shown(&h, "Deployments / payments / payments-gateway"));
    assert!(editor_open(&h));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!editor_open(&h));
    assert!(shown(&h, "Live, watching 6 deployments"));
}

#[test]
fn y_opens_edit_yaml_for_a_selected_pod_node_and_kind_row() {
    let mut h = staging();
    go(&mut h, "Pods");
    wait_until(&mut h, "live pods", |h| shown(h, "Live, watching"));
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(shown(&h, "Pods / checkout / checkout-api-7d9f8c6b5-2xkqp"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    go(&mut h, "Services");
    wait_until(&mut h, "live services", |h| shown(h, "Live, watching"));
    h.get_by_label("checkout-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(shown(&h, "Services / checkout / checkout-api"));
}

#[test]
fn secrets_cannot_be_opened_for_editing_with_y() {
    // derived: rule D7, Secrets cannot be edited as YAML, so Y on that screen does nothing.
    let mut h = staging();
    go(&mut h, "Secrets");
    wait_until(&mut h, "live secrets", |h| shown(h, "Values stay hidden"));
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(!editor_open(&h));
}

#[test]
fn leaving_for_another_screen_closes_edit_yaml() {
    let mut h = staging();
    go(&mut h, "Deployments");
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(editor_open(&h));
    h.key_press(egui::Key::F);
    h.run_steps(3);
    assert!(!editor_open(&h));
    assert!(shown(&h, "svc/checkout-api"));
}

#[test]
fn the_palette_lists_the_new_screens_and_commands() {
    let mut h = staging();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    for text in ["Port forwards", "Terminals"] {
        assert!(shown(&h, text), "{text} is not in the palette");
    }
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(2);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(">");
    h.run_steps(3);
    assert!(shown(&h, "Edit YAML of selected object"));
    assert!(shown(&h, "Toggle terminal dock"));
    // With no row selected the edit command cannot run; the toggle can.
    let disabled = |h: &H, label: &str| h.get_by_label(label).accesskit_node().is_disabled();
    assert!(disabled(&h, "Edit YAML of selected object"));
    assert!(!disabled(&h, "Toggle terminal dock"));
}

#[test]
fn the_palettes_edit_command_runs_once_a_row_is_selected() {
    let mut h = staging();
    go(&mut h, "Deployments");
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(2);
    // The list's own filter is a text input too; the palette is drawn over it, so it is last.
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .last()
        .expect("the palette input")
        .type_text(">edit yaml");
    h.run_steps(3);
    assert!(
        !h.get_by_label("Edit YAML of selected object")
            .accesskit_node()
            .is_disabled()
    );
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(shown(&h, "Deployments / payments / payments-gateway"));
}

#[test]
fn a_context_switch_closes_edit_yaml_but_keeps_the_forwards() {
    // derived: rule A5, an edit names an object of the context it was opened for; the forwards
    // belong to the engine and to their own context.
    let mut h = staging();
    go(&mut h, "Deployments");
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    h.run_steps(3);
    assert!(editor_open(&h));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(5);
    assert!(!editor_open(&h));
    h.key_press(egui::Key::F);
    h.run_steps(3);
    assert!(shown(&h, "svc/metrics-relay"));
}

#[test]
fn closing_the_side_pane_deselects_the_row_so_y_has_nothing_to_edit() {
    // derived: the mock's `closePane` empties the screen's selection (design/mock/index.html,
    // `S.sel`, `S.gsel`), so with the pane closed no row is selected and Y opens nothing.
    for (screen, wait, row) in [
        ("Pods", "Live, watching", "checkout-api-7d9f8c6b5-2xkqp"),
        (
            "Deployments",
            "Live, watching 6 deployments",
            "payments-gateway",
        ),
        ("Nodes", "Live, watching", "ip-10-4-2-57.example.internal"),
        ("Services", "Live, watching", "checkout-api"),
    ] {
        let mut h = staging();
        go(&mut h, screen);
        wait_until(&mut h, "the live list", |h| shown(h, wait));
        h.get_by_label(row).click();
        h.run_steps(3);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        h.key_press(egui::Key::Y);
        h.run_steps(3);
        assert!(
            !editor_open(&h),
            "{screen}: Y edited a row after the pane closed"
        );
    }
}

#[test]
fn closing_the_pods_pane_clears_the_selected_pod() {
    // derived: as above, read straight from the list's state.
    let mut h = staging();
    go(&mut h, "Pods");
    wait_until(&mut h, "live pods", |h| shown(h, "Live, watching"));
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    h.run_steps(3);
    assert!(h.state().selected_pod().is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().selected_pod(), None);
}
