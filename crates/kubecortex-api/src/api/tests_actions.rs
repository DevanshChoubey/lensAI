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
use kubecortex_core::{Action, ActionOutcome, ActionRisk, DryRun, QueryErrorKind, ResourceKind};
use std::sync::atomic::Ordering;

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
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let target = pod_ref("prod-payments");

    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md): a protected context is production, where a pod delete is not
    // offered. Was: a plan needing the exact typed name, then Done with "api-1"; now refused
    // at prepare, before the dry run, whatever name would be typed.
    let error = wait_ticket(api.prepare(Action::DeletePod, target)).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(
        spy.executes.load(Ordering::SeqCst),
        0,
        "nothing reached the cluster"
    );
}

#[test]
fn an_eviction_is_refused_on_a_protected_context_before_any_call_and_names_the_reason() {
    // provenance: derived from rule A11 ("restart, cordon, drain, evict, shells ... are not
    // offered" on production) and design/mock/index.html `PROD_BLOCK.evict`.
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let error = wait_ticket(api.prepare(Action::EvictPod, pod_ref("prod-payments"))).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
    assert!(
        error.message.contains("a pod eviction is not offered"),
        "{}",
        error.message
    );
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
    // And on an unprotected context the same eviction prepares and runs.
    let plan = wait_ticket(api.prepare(Action::EvictPod, pod_ref("staging-eu"))).unwrap();
    assert_eq!(plan.action(), Action::EvictPod);
    assert!(!plan.needs_typed_name());
}

#[test]
fn protecting_a_context_after_prepare_still_requires_the_name() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(!plan.needs_typed_name());
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    cancelled_reason(wait_ticket(api.confirm(plan, Confirmation::default())));
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unprotected_context_needs_no_typed_name() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `set_protected(.., false)` cleared the flag; now that is refused,
    // so the flag is cleared through `turn_off_production` with the name typed.
    assert!(api.set_protected(&ctx("staging-eu"), false).is_err());
    api.turn_off_production(&ctx("staging-eu"), "staging-eu")
        .unwrap();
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
