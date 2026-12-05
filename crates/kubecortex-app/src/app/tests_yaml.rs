//! The Edit YAML screen driven through the whole app over `FixtureBackend::demo_with_apply`:
//! the dry run, the plan bound to its text, the apply confirmation and the conflict view.
//! provenance: derived from `design/mock/index.html` (`SCREENS.yaml`, `CONFIRMS.apply`) and from
//! rules A4 (a confirmation is the only way to apply), A5 (a plan is bound to the exact text and
//! a conflict is never retried), A9 (text is kept as typed) and D7 (the text is never printed).

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{ApplyBehavior, FixtureBackend};

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const COMMAND_SHIFT: egui::Modifiers = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Staging-eu open on Deployments, `payments-gateway` selected, `Y` pressed and its text read.
fn editor(apply: &ApplyBehavior) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(
        Arc::new(FixtureBackend::demo_with_apply(apply)),
        clock,
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.get_all_by_label("Deployments")
        .next()
        .expect("a sidebar entry")
        .click();
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    wait_until(&mut h, "the object's text", |h| {
        // "Reading the object" appears only after a delay, so its absence does not mean the text
        // is there. Dry run is enabled only once it is.
        h.query_by_label("Dry runCtrl+Enter")
            .is_some_and(|dry_run| !dry_run.accesskit_node().is_disabled())
    });
    h
}

/// The mock's edit: the image goes from 7.0.0 back to 6.4.2.
fn edit_image(h: &mut H) {
    assert!(
        h.state_mut()
            .edit_text_with(|text| text.replacen(":7.0.0", ":6.4.2", 1))
    );
    h.run_steps(2);
}

fn dry_run(h: &mut H, answer: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    wait_until(h, answer, |h| shown(h, answer));
}

fn disabled(h: &H, hint: &str) -> bool {
    h.get_by_label_contains(hint).accesskit_node().is_disabled()
}

#[test]
fn a_dry_run_passes_and_lists_the_one_field_that_changes() {
    // derived: the mock's ok state: one field changes, the image.
    let mut h = editor(&ApplyBehavior::Accept);
    edit_image(&mut h);
    assert!(disabled(&h, "Ctrl+Shift+Enter"), "no plan yet, no Apply");
    dry_run(&mut h, "Server dry run passed");
    assert!(shown(&h, "What changes"));
    assert!(shown(&h, "containers[gateway].image"));
    assert!(shown(&h, "Schema valid"));
    assert!(shown(&h, "Up to date"));
    assert!(!disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn any_edit_after_the_dry_run_drops_the_plan_so_apply_is_not_offered() {
    // derived: rule A5, a plan is bound to the exact text the server looked at.
    let mut h = editor(&ApplyBehavior::Accept);
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run passed");
    assert!(
        h.state_mut()
            .edit_text_with(|text| format!("{text}# one more edit\n"))
    );
    h.run_steps(3);
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
    assert!(!shown(&h, "Server dry run passed"));
    assert!(shown(&h, "Not checked yet"));
}

#[test]
fn text_that_is_not_yaml_is_marked_and_nothing_is_sent() {
    // derived: the mock's invalid state: `replicas: [3` is never closed.
    let mut h = editor(&ApplyBehavior::Accept);
    assert!(
        h.state_mut()
            .edit_text_with(|text| text.replacen("replicas: 3", "replicas: [3", 1))
    );
    h.run_steps(2);
    dry_run(&mut h, "Not valid YAML");
    assert!(shown(&h, "nothing was sent to the cluster"));
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn a_rejected_dry_run_shows_the_servers_words_and_blocks_apply() {
    // derived: the mock's rejected state names the admission webhook; nothing was applied.
    let rejected = ApplyBehavior::Reject(FixtureBackend::MOCK_WEBHOOK_REJECTION.to_owned());
    let mut h = editor(&rejected);
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run rejected");
    assert!(shown(&h, "images.policy.example.com"));
    // The cluster's refusal is a named check, not only the words (the mock's rejected state).
    assert!(shown(&h, "Refused by the cluster"));
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn an_object_that_moved_before_the_dry_run_shows_the_conflict_first() {
    // derived: the mock's conflict state: opened 884213, the cluster has 884297, both columns.
    let mut h = editor(&ApplyBehavior::MovedBeforePrepare);
    edit_image(&mut h);
    dry_run(
        &mut h,
        "Conflict: the Deployment changed since you opened it",
    );
    assert!(shown(&h, "Cluster now and your edit"));
    assert!(shown(&h, "Reload, keep my edits"));
    assert!(shown(&h, "Discard my edits"));
    assert!(!shown(&h, "Server dry run rejected"), "the conflict wins");
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn apply_asks_for_confirmation_and_a_closed_dialog_gives_the_plan_back() {
    // derived: rule A4, Apply only opens the confirmation; closing it sends nothing and the
    // plan the user already checked is still there.
    let mut h = editor(&ApplyBehavior::Accept);
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run passed");
    h.key_press_modifiers(COMMAND_SHIFT, egui::Key::Enter);
    wait_until(&mut h, "the apply dialog", |h| shown(h, "Apply changes?"));
    h.key_press(egui::Key::Escape);
    wait_until(&mut h, "the dialog to close", |h| {
        !shown(h, "Apply changes?")
    });
    assert!(shown(&h, "Server dry run passed"));
    assert!(!disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn confirming_applies_and_the_object_is_read_again() {
    let mut h = editor(&ApplyBehavior::Accept);
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run passed");
    h.key_press_modifiers(COMMAND_SHIFT, egui::Key::Enter);
    wait_until(&mut h, "the apply dialog", |h| shown(h, "Apply changes?"));
    h.get_by_label("Apply changes").click();
    wait_until(&mut h, "the result", |h| shown(h, "Applied:"));
    assert!(!shown(&h, "Apply changes?"));
}

#[test]
fn an_object_that_moves_after_the_dry_run_ends_in_the_conflict_view_and_is_never_retried() {
    // derived: rule A5, the replace is bound to the opened version; a 409 is shown, not retried.
    let mut h = editor(&ApplyBehavior::MovedAfterPrepare);
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run passed");
    h.key_press_modifiers(COMMAND_SHIFT, egui::Key::Enter);
    wait_until(&mut h, "the apply dialog", |h| shown(h, "Apply changes?"));
    h.get_by_label("Apply changes").click();
    wait_until(&mut h, "the conflict", |h| {
        shown(h, "Conflict: the Deployment changed since you opened it")
    });
    assert!(!shown(&h, "Apply changes?"));
    assert!(shown(&h, "Reload, keep my edits"));
    // derived: the dry run passed before the object moved, so the conflict keeps that check and
    // adds that the opened version is out of date (`Api::confirm_apply`, `conflict_checks`).
    assert!(shown(&h, "Schema valid"));
    assert!(shown(&h, "Out of date"));
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn discard_puts_the_clusters_text_back() {
    let mut h = editor(&ApplyBehavior::MovedBeforePrepare);
    edit_image(&mut h);
    dry_run(&mut h, "Conflict:");
    h.get_by_label("Discard my edits").click();
    wait_until(&mut h, "the discard", |h| {
        shown(h, "Your edits were discarded")
    });
    assert!(!shown(&h, "Reload, keep my edits"));
}

#[test]
fn reload_keeps_the_edits_and_runs_the_dry_run_again_without_applying() {
    let mut h = editor(&ApplyBehavior::MovedBeforePrepare);
    edit_image(&mut h);
    dry_run(&mut h, "Conflict:");
    h.get_by_label("Reload, keep my edits").click();
    wait_until(&mut h, "the reload", |h| {
        shown(h, "Your edits are kept and bound to resourceVersion")
    });
    // The fixture's object keeps moving, so the dry run on the reloaded text is a conflict
    // again; what matters is that nothing was applied and Apply is still not offered.
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}

#[test]
fn esc_on_edited_text_warns_first_and_closes_on_the_second_press() {
    // derived: a slip of the key must not lose an edit.
    let mut h = editor(&ApplyBehavior::Accept);
    edit_image(&mut h);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(shown(&h, "Unapplied edits"));
    assert!(h.query_all_by_label("Edit YAML").next().is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_all_by_label("Edit YAML").next().is_none());
}

#[test]
fn a_secret_is_never_read_by_the_editor_and_the_screen_says_it_is_not_supported() {
    // derived: rule D7, a Secret's values never reach a screen, a log or an error, so the
    // editor refuses the object for good: the engine's `Unsupported` is a "Not supported" notice
    // (a Warn, not a failure), with no text to edit and no dry run to run.
    let mut h = editor(&ApplyBehavior::Accept);
    let secret = kubecortex_core::ObjectRef {
        context: kubecortex_core::ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: kubecortex_core::ResourceKind::Secret,
        name: "payments-gateway-db".to_owned(),
    };
    assert!(h.state_mut().open_editor_for(secret));
    wait_until(&mut h, "the notice", |h| shown(h, "Not supported"));
    assert!(shown(&h, "never read"));
    assert!(disabled(&h, "Ctrl+Shift+Enter"));
}
