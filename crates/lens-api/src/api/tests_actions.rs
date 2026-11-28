//! The confirmation gate through `Api`, over the fixture backend (rules A4, A5, A10).
//!
//! Provenance for every expectation: derived from rules A4 (destructive actions are confirmed,
//! dry run first, protected contexts need the typed name) and A5 (confirmations bind to context
//! and resource version, a switch cancels them, a conflict is reported and never retried) in
//! docs/engineering-rules.md, and from the wording fixed in docs/plans/wave-2.md. The fixture's
//! resource version "4821" is a made-up constant, not observed cluster behaviour.
#![cfg(feature = "fixtures")]

use super::test_support::{api_with, ctx, pod_ref};
use super::test_support_free::wait_ticket;
use crate::{ActionBehavior, Confirmation, FIXTURE_RESOURCE_VERSION};
use lens_core::{Action, ActionOutcome, ActionRisk, DryRun, QueryErrorKind, ResourceKind};
use std::sync::atomic::Ordering;

fn typed(name: &str) -> Confirmation {
    Confirmation {
        typed_name: Some(name.to_owned()),
    }
}

fn cancelled_reason(outcome: ActionOutcome) -> String {
    let ActionOutcome::Cancelled { reason } = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    reason
}

#[test]
fn prepare_then_confirm_deletes_with_the_prepared_version() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();

    // What the dialog shows (rule A4).
    assert_eq!(plan.action(), Action::DeletePod);
    assert_eq!(plan.target(), &pod_ref("staging-eu"));
    assert_eq!(
        plan.effect(),
        "Deletes pod api-1 in payments on staging-eu. \
         Its controller, if any, creates a replacement."
    );
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.risk(), ActionRisk::Destructive);
    assert!(!plan.needs_typed_name());
    assert_eq!(plan.resource_version(), FIXTURE_RESOURCE_VERSION);

    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert_eq!(
        outcome,
        ActionOutcome::Done {
            summary: "pod api-1 was deleted".to_owned()
        }
    );
    // Rule A5: the real call carried the version the plan was prepared at.
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
    assert_eq!(*spy.versions.lock().unwrap(), [FIXTURE_RESOURCE_VERSION]);
}

#[test]
fn confirm_after_cancel_pending_is_cancelled_and_touches_nothing() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    api.cancel_pending(&ctx("staging-eu"));
    let reason = cancelled_reason(wait_ticket(api.confirm(plan, Confirmation::default())));
    assert!(
        reason.contains("staging-eu"),
        "reason names the context: {reason}"
    );
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn cancelling_one_context_leaves_other_contexts_plans_alone() {
    // Epochs are per context (rule A5 says switching *a* context cancels *its* confirmations).
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    api.cancel_pending(&ctx("prod-payments"));
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_plan_prepared_after_cancel_pending_is_valid() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.cancel_pending(&ctx("staging-eu"));
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
}

#[test]
fn protected_context_needs_the_exact_typed_name() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("prod-payments"), true);
    let target = pod_ref("prod-payments");

    let plan = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap();
    assert!(plan.needs_typed_name());
    let reason = cancelled_reason(wait_ticket(api.confirm(plan, typed("api-2"))));
    assert!(
        reason.contains("api-1"),
        "reason names what to type: {reason}"
    );

    let plan = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap();
    cancelled_reason(wait_ticket(api.confirm(plan, Confirmation::default())));
    // Case matters: Kubernetes names are case-sensitive.
    let plan = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap();
    cancelled_reason(wait_ticket(api.confirm(plan, typed("API-1"))));
    assert_eq!(
        spy.executes.load(Ordering::SeqCst),
        0,
        "no wrong name reached the cluster"
    );

    let plan = wait_ticket(api.prepare(Action::DeletePod, target)).unwrap();
    let outcome = wait_ticket(api.confirm(plan, typed("api-1")));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
}

#[test]
fn protecting_a_context_after_prepare_still_requires_the_name() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(!plan.needs_typed_name());
    api.set_protected(&ctx("staging-eu"), true);
    cancelled_reason(wait_ticket(api.confirm(plan, Confirmation::default())));
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unprotected_context_needs_no_typed_name() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("staging-eu"), true);
    api.set_protected(&ctx("staging-eu"), false);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(!plan.needs_typed_name());
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
}

#[test]
fn a_conflict_is_reported_once_and_never_retried() {
    let (api, spy) = api_with(&ActionBehavior::Conflict, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    let ActionOutcome::Conflict {
        confirmed_version, ..
    } = outcome
    else {
        panic!("expected Conflict, got {outcome:?}");
    };
    assert_eq!(confirmed_version, FIXTURE_RESOURCE_VERSION);
    assert_eq!(
        spy.executes.load(Ordering::SeqCst),
        1,
        "a conflict is not retried (A5)"
    );
}

#[test]
fn delete_pod_needs_a_dry_run_so_no_dry_run_blocks_it() {
    // Action::DeletePod supports a dry run (Kubernetes DELETE accepts dryRun=All), so a
    // backend that offers none must not slip the action past rule A4's "show the dry run".
    let (api, spy) = api_with(
        &ActionBehavior::NoDryRun("not offered here".to_owned()),
        vec![],
    );
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::NotOffered { .. }));
    cancelled_reason(wait_ticket(api.confirm(plan, Confirmation::default())));
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn preparing_a_pod_that_does_not_exist_is_an_error_not_a_plan() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let mut target = pod_ref("staging-eu");
    target.name = "ghost".to_owned();
    let error = wait_ticket(api.prepare(Action::DeletePod, target)).unwrap_err();
    assert!(error.message.contains("ghost"), "{error}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn preparing_with_the_wrong_kind_or_no_namespace_is_refused_before_any_call() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    let mut wrong_kind = pod_ref("staging-eu");
    wrong_kind.kind = ResourceKind::Namespace;
    let error = wait_ticket(api.prepare(Action::DeletePod, wrong_kind)).unwrap_err();
    assert!(error.message.contains("Pod"), "{error}");

    let mut no_namespace = pod_ref("staging-eu");
    no_namespace.namespace = None;
    let error = wait_ticket(api.prepare(Action::DeletePod, no_namespace)).unwrap_err();
    assert!(error.message.contains("namespace"), "{error}");
}

#[test]
fn an_unknown_context_fails_prepare_with_its_own_kind() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    let error = wait_ticket(api.prepare(Action::DeletePod, pod_ref("nowhere"))).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::BadKubeconfig);
}
