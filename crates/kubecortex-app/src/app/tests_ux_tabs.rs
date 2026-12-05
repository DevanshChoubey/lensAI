//! The UX recheck's tab and dock rows through the whole app over the demo fixtures: the tab keys
//! (UXR-T3) and the dock's cross, confirmation, ended actions, empty bar and height (UXR-K1, K2,
//! K4, K5). provenance: derived from docs/plans/ux-recheck.md and the mock's `dockHtml`,
//! `dockCloseReq`, `openDockClose` and `KEYMAP` (design/mock/index.html); the scripted pod is the
//! fixture's (`kubecortex-api` `fixture_exec`).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;

type H = Harness<'static, App>;

const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";

fn staging() -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn go(h: &mut H, title: &str) {
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .click();
    h.run_steps(3);
}

/// A shell in the checkout pod's `api` container, at its prompt.
fn open_exec(h: &mut H) {
    go(h, "Pods");
    wait_until(h, "the pods", |h| shown(h, POD));
    h.get_by_label(POD).click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_until(h, "the container picker", |h| shown(h, "Which container"));
    h.get_by_label("Open shell in container api").click();
    wait_until(h, "the prompt", |h| shown(h, "/app $"));
}

fn type_line(h: &mut H, line: &str) {
    h.event(egui::Event::Text(line.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
}

// UXR-T3: "Ctrl+W closes the tab, Ctrl+Shift+T reopens it", outside the terminal.
#[test]
fn ctrl_w_closes_the_active_tab_and_ctrl_shift_t_reopens_it() {
    let mut h = staging();
    go(&mut h, "Events");
    h.get_by_label("Close tab Events");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    h.run_steps(3);
    assert!(!shown(&h, "Close tab Events"), "the tab closed");
    let ctrl_shift = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);
    h.key_press_modifiers(ctrl_shift, egui::Key::T);
    h.run_steps(3);
    h.get_by_label("Close tab Events");
}

// UXR-K5: with no session the strip says "No terminal sessions" and "New terminal" has words.
#[test]
fn the_empty_dock_says_no_terminal_sessions() {
    let mut h = staging();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "No terminal sessions"));
    h.get_by_label("New terminal");
}

// UXR-K2: Maximise fills the window but for the bars above; Restore brings the height back. The
// dock's button is an icon, two spaces and the word; the window's own is the word alone (Wave 22).
#[test]
fn the_dock_maximises_and_restores() {
    let mut h = staging();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    h.get_by_label_contains("  Maximise").click();
    h.run_steps(3);
    h.get_by_label_contains("Restore").click();
    h.run_steps(3);
    h.get_by_label_contains("  Maximise");
}

// UXR-K1: a middle click on a live pod shell's tab asks first, in the mock's words.
#[test]
fn a_middle_click_on_a_live_pod_shell_asks_before_ending_it() {
    let mut h = staging();
    open_exec(&mut h);
    h.get_by_label(&format!("sh: {POD}"))
        .click_button(egui::PointerButton::Middle);
    wait_until(&mut h, "the confirmation", |h| {
        shown(h, &format!("End the shell in {POD}?"))
    });
    assert!(shown(&h, "End and close"));
    h.run_steps(5);
    h.get_by_label("End and close").click();
    h.run_steps(5);
    assert!(!shown(&h, &format!("sh: {POD}")), "the tab closed");
}

// UXR-K4: an ended session offers Reconnect, Close tab and Copy all text; Close tab closes it
// without asking ("Ended sessions close without asking").
#[test]
fn an_ended_session_offers_reconnect_close_and_copy() {
    let mut h = staging();
    open_exec(&mut h);
    type_line(&mut h, "wget -qO- localhost:8080/healthz");
    type_line(&mut h, "ls");
    wait_until(&mut h, "the banner", |h| shown(h, "Session ended at "));
    h.run_steps(3);
    h.get_by_label("Reconnect");
    h.get_by_label("Copy all text");
    h.get_by_label("Close tab").click();
    h.run_steps(3);
    assert!(!shown(&h, &format!("sh: {POD}")), "the ended tab closed");
    assert!(!shown(&h, "Keep open"), "nothing was asked");
}

// The confirmation for a live shell opens near the top of the window (the mock's `padding-top:12vh`),
// not in the middle of it.
#[test]
fn the_close_confirmation_sits_near_the_top_of_the_window() {
    let mut h = staging();
    open_exec(&mut h);
    h.get_by_label(&format!("sh: {POD}"))
        .click_button(egui::PointerButton::Middle);
    let ask = format!("End the shell in {POD}?");
    wait_until(&mut h, "the confirmation", |h| shown(h, &ask));
    h.run_steps(3);
    let top = h
        .query_all_by_label_contains(&ask)
        .next()
        .expect("the confirmation title")
        .rect()
        .top();
    assert!(
        top < 900.0 * 0.3,
        "the confirmation starts at {top}, not near the top"
    );
}
