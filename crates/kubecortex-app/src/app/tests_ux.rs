//! The UX recheck through the whole app (`docs/plans/ux-recheck.md`), over the demo fixtures with
//! `staging-eu` renamed to the mock's unrecognised long name (`LONG_CTX[7]`, fictional, rule E7).

use super::tests::{harness_sized, has_label, wait_until};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::FixtureBackend;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const UNPARSED: &str = "team-a-shared-services-admin@corp-k8s-07.example.internal";
/// derived: the mock's `mid(name, 32)`: the first 16 and last 15 characters around `…`.
const CUT: &str = "team-a-shared-se\u{2026}xample.internal";

fn long_staging() -> egui_kittest::Harness<'static, super::App> {
    let backend = FixtureBackend::demo_with_names(&[("staging-eu", UNPARSED)], &[]);
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h
}

// derived: UXR-C1 and the mock's `renderStatus`: the status bar names the context with
// `mid(ctx().name, 32)`, never the whole name.
#[test]
fn the_status_bar_cuts_a_long_context_name_like_the_mock() {
    let h = long_staging();
    h.get_by_label(&format!("Status: {CUT}"));
    assert!(h.query_by_label(&format!("Status: {UNPARSED}")).is_none());
}

// derived: UXR-C1, the pod "on …" line: the page says which context, cut as the chip is.
#[test]
fn the_pod_page_names_a_long_context_with_a_middle_cut() {
    let mut h = long_staging();
    h.get_all_by_label("Pods")
        .next()
        .expect("Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h.get_by_label("payments-gateway-66b4d7c8f-lm5sd").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the detail", |h| has_label(h, "Collapse"));
    // The "on" line shows the cut form (the status bar's is named "Status: …").
    h.get_by_label(CUT);
    assert!(h.query_by_label(UNPARSED).is_none());
}

// derived: UXR-F3: the status bar's connection word is a button ("Connection: Live").
#[test]
fn the_status_bar_connection_word_is_a_button() {
    // Wave 19 U18 (owner decision 4): a screen whose header row says "Live" does not repeat it in
    // the status bar, so the button is looked for on Settings, which has no such line.
    let mut h = long_staging();
    assert!(
        h.query_by_label("Connection: Live").is_none(),
        "the header already says it"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    let button = h.get_by_label("Connection: Live");
    assert_eq!(
        button.accesskit_node().role(),
        egui::accesskit::Role::Button
    );
}

// derived: UXR-C3 and the mock's keyboard handler (`k==="c"` opens `ctxsw`): `C` opens the context
// switcher, which lists the demo's contexts by display name.
#[test]
fn c_opens_the_context_switcher() {
    let mut h = long_staging();
    assert!(h.query_by_label("Switch context").is_none());
    h.key_press(egui::Key::C);
    h.run_steps(2);
    h.get_by_label("Switch context");
    h.get_by_label("Switch to kind-dev");
}
