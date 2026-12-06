//! The confirmation for the actions Wave 3 adds: Scale with its replicas field, Restart, and the
//! partial outcome of a drain. Driven through `Api` over `FixtureBackend` behind the counting
//! `Spy` of `tests.rs` (rule E4: no network, no wall clock). All data is fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (`FORMS.scale`: a replicas field and "Next",
//! which shows the confirmation with the dry run; `CONFIRMS.scale` and `CONFIRMS.restart`: the
//! verb is the button) and rules A4 (nothing runs before the user confirms; the dry run is shown)
//! and A5 (a changed object is reported, never retried). Effect sentences are `Action::effect`'s,
//! pinned in `kubecortex-core/src/action.rs`. Words that come from the fixture backend (the dry-run
//! summary, "was scaled to") are shown verbatim, so the tests check that they are shown, not that
//! they are right. What must not run is asserted on what the spy saw reach the backend, not on
//! what the dialog says, so a stale plan cannot hide behind a hidden button.

use super::tests::{Host, Spy, has, host, wait};
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::ActionBehavior;
use kubecortex_core::{Action, ContextId, ObjectRef, ResourceKind};
use std::sync::Arc;

fn target(kind: ResourceKind, namespace: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

/// An open dialog for `action` on `kind`/`name` of the fixture, with the host drawn once.
fn open(
    spy: &Arc<Spy>,
    action: Action,
    kind: ResourceKind,
    namespace: Option<&str>,
    name: &str,
) -> Harness<'static, Host> {
    let mut h = host(spy);
    h.step();
    let Host { api, confirm } = h.state_mut();
    assert!(confirm.request(api, action, target(kind, namespace, name)));
    h.run_steps(2);
    h
}

fn scale_dialog(spy: &Arc<Spy>) -> Harness<'static, Host> {
    open(
        spy,
        Action::ScaleDeployment { replicas: 3 },
        ResourceKind::Deployment,
        Some("web"),
        "api",
    )
}

/// Replaces the text of the replicas field.
fn type_replicas(h: &mut Harness<'static, Host>, text: &str) {
    let field = h
        .get_all_by_role(Role::TextInput)
        .next()
        .expect("the replicas field");
    field.click();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    if !text.is_empty() {
        h.get_all_by_role(Role::TextInput)
            .next()
            .expect("the replicas field")
            .type_text(text);
    }
    h.run_steps(2);
}

fn replicas_value(h: &Harness<'static, Host>) -> String {
    h.get_all_by_role(Role::TextInput)
        .next()
        .expect("the replicas field")
        .accesskit_node()
        .value()
        .map_or_else(String::new, |v| v.clone())
}

fn is_disabled(h: &Harness<'static, Host>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn scale_opens_on_a_replicas_field_showing_the_current_count_and_asks_the_server_nothing() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let h = scale_dialog(&spy);
    h.get_by_label("Scale deployment");
    h.get_by_label("Currently 3 replicas.");
    assert_eq!(replicas_value(&h), "3");
    h.get_by_label("Next");
    assert!(!is_disabled(&h, "Next"));
    assert!(spy.prepared().is_empty(), "nothing is prepared before Next");
    assert_eq!(spy.executes(), 0);
}

#[test]
fn next_prepares_the_number_entered_and_confirming_runs_exactly_that() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    type_replicas(&mut h, "5");
    h.get_by_label("Next").click();
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    h.get_by_label("Scale deployment?");
    h.get_by_label_contains("Sets deployment api in web on lab to 5 replicas.");
    h.get_by_label_contains("would scale from 3 to 5 replicas");
    assert_eq!(
        spy.prepared(),
        vec![Action::ScaleDeployment { replicas: 5 }]
    );
    assert_eq!(spy.executes(), 0, "preparing changes nothing");
    h.get_by_label("Scale deployment").click();
    wait(&mut h, "the toast", |h| {
        has(h, "deployment api was scaled to 5 replicas")
    });
    assert_eq!(
        spy.executed(),
        vec![Action::ScaleDeployment { replicas: 5 }]
    );
}

#[test]
fn the_replicas_field_takes_digits_only() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    type_replicas(&mut h, "a4-b0.");
    assert_eq!(replicas_value(&h), "40");
    h.get_by_label("Next").click();
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    assert_eq!(
        spy.prepared(),
        vec![Action::ScaleDeployment { replicas: 40 }]
    );
}

#[test]
fn an_empty_field_cannot_go_next_and_is_never_read_as_zero() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    type_replicas(&mut h, "");
    assert_eq!(replicas_value(&h), "");
    h.get_by_label("Enter the number of replicas.");
    assert!(is_disabled(&h, "Next"));
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(spy.prepared().is_empty(), "an empty field prepares nothing");
}

#[test]
fn a_number_too_big_for_a_u32_cannot_go_next() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    // u32::MAX is 4294967295; one more does not fit.
    type_replicas(&mut h, "4294967296");
    h.get_by_label_contains("more than a replica count can be");
    assert!(is_disabled(&h, "Next"));
    assert_eq!(spy.prepared().len(), 0);
}

#[test]
fn a_number_the_api_cannot_hold_is_refused_by_the_gate_and_shown() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    // i32::MAX is 2147483647: the API's replicas field is a 32-bit integer.
    type_replicas(&mut h, "2147483648");
    h.get_by_label("Next").click();
    wait(&mut h, "the refusal", |h| {
        has(h, "more than the API accepts")
    });
    h.get_by_label_contains("2147483648 replicas is more than the API accepts");
    h.get_by_label_contains("Nothing was changed.");
    assert!(
        spy.prepared().is_empty(),
        "the gate refused before the backend"
    );
    assert_eq!(spy.executes(), 0);
}

#[test]
fn editing_the_number_after_next_drops_the_plan_and_only_the_new_number_can_run() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    type_replicas(&mut h, "5");
    h.get_by_label("Next").click();
    wait(&mut h, "the plan for 5", |h| has(h, "Dry run: allowed."));
    assert!(!is_disabled(&h, "Scale deployment"));

    // The user changes their mind: the plan for 5 must not be confirmable any more.
    type_replicas(&mut h, "7");
    assert!(
        h.get_all_by_role(Role::Button)
            .all(|b| b.accesskit_node().label().as_deref() != Some("Scale deployment")),
        "there is no confirm button for a plan of another number"
    );
    assert!(!has(&h, "Scale deployment?"), "the confirmation is gone");
    h.get_by_label("Next");
    assert!(!has(&h, "Dry run: allowed."), "the old dry run is gone");
    assert_eq!(spy.executes(), 0);

    h.get_by_label("Next").click();
    wait(&mut h, "the plan for 7", |h| {
        has(h, "Sets deployment api in web on lab to 7 replicas.")
    });
    h.get_by_label("Scale deployment").click();
    wait(&mut h, "the toast", |h| {
        has(h, "deployment api was scaled to 7 replicas")
    });
    assert_eq!(
        spy.prepared(),
        vec![
            Action::ScaleDeployment { replicas: 5 },
            Action::ScaleDeployment { replicas: 7 }
        ]
    );
    assert_eq!(
        spy.executed(),
        vec![Action::ScaleDeployment { replicas: 7 }]
    );
}

#[test]
fn scaling_to_zero_says_it_deletes_every_pod() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    type_replicas(&mut h, "0");
    h.get_by_label("Next").click();
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    h.get_by_label_contains(
        "Scales deployment api in web on lab to 0 replicas. All its pods are deleted and \
         nothing serves until it is scaled up again.",
    );
    assert_eq!(spy.executes(), 0);
}

#[test]
fn a_context_switch_closes_the_form_and_nothing_was_sent() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = scale_dialog(&spy);
    assert!(h.state().confirm.is_open());
    let lab = ContextId("lab".to_owned());
    let Host { api, confirm } = h.state_mut();
    confirm.switched_from(api, &lab);
    h.run_steps(2);
    assert!(!h.state().confirm.is_open());
    assert_eq!(spy.prepared().len(), 0);
    assert_eq!(spy.executes(), 0);
}

#[test]
fn restart_prepares_at_once_and_runs_after_the_button() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = open(
        &spy,
        Action::RestartDeployment,
        ResourceKind::Deployment,
        Some("web"),
        "api",
    );
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    h.get_by_label("Restart deployment?");
    h.get_by_label_contains("Restarts deployment api in web on lab: every pod is replaced");
    h.get_by_label_contains("would be restarted");
    assert_eq!(spy.prepared(), vec![Action::RestartDeployment]);
    assert_eq!(spy.executes(), 0);
    h.get_by_label("Restart deployment").click();
    wait(&mut h, "the toast", |h| {
        has(h, "deployment api is restarting")
    });
    assert_eq!(spy.executed(), vec![Action::RestartDeployment]);
}

#[test]
fn a_partial_drain_lists_what_is_left_with_its_reason_and_says_the_node_stays_cordoned() {
    let spy = Spy::new(&ActionBehavior::Accept);
    let mut h = open(
        &spy,
        Action::DrainNode,
        ResourceKind::Node,
        None,
        "node-a.example.com",
    );
    wait(&mut h, "the plan", |h| has(h, "Dry run: allowed."));
    h.get_by_label("Drain node").click();
    wait(&mut h, "the outcome", |h| has(h, "Drain partly done"));
    h.get_by_label("Some of it ran and some of it did not.");
    h.get_by_label("Done: node node-a.example.com was cordoned and 0 pods were evicted");
    h.get_by_label("Not done: web/api-1: blocked by a PodDisruptionBudget");
    // The lines stack (a layout bug once drew them as one-letter-wide columns).
    assert!(
        h.get_by_label_contains("The node stays cordoned")
            .rect()
            .width()
            > 200.0
    );
    h.get_by_label_contains("The node stays cordoned");
    // The dialog stays until the user closes it, and offers Close, not another Drain.
    assert!(h.query_by_label("Drain node").is_none());
    // The dialog grows over a few frames; click only once the button has settled.
    h.run_steps(5);
    h.get_by_label_contains("Close").click();
    h.run_steps(6);
    assert!(!h.state().confirm.is_open());
    assert_eq!(spy.executed(), vec![Action::DrainNode]);
}
