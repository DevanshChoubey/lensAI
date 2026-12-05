//! Tests for the secret reveal (rules A4, A5, D7): the gate it shares with `Api::confirm`, the
//! version binding, the expiry, and that no value ever reaches a `Debug` or an error. Expected
//! values are derived by hand in each test from the rule it names.
#![cfg(feature = "fixtures")]

use super::test_support::{SENTINEL, api_with_secrets, ctx, secret_ref};
use super::test_support_free::{FixedClock, wait_ticket};
use crate::fixture_backend::RevealBehavior;
use crate::{Confirmation, FIXTURE_RESOURCE_VERSION, REVEAL_LIFETIME, RevealPlan, Revealed};
use kubecortex_core::{Clock, QueryError, QueryErrorKind};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn typed(name: &str) -> Confirmation {
    Confirmation {
        typed_name: Some(name.to_owned()),
    }
}

fn plan_for(api: &super::Api, context: &str) -> RevealPlan {
    wait_ticket(api.prepare_reveal(secret_ref(context), "password".to_owned())).unwrap()
}

fn refusal(result: Result<Revealed, QueryError>) -> QueryError {
    match result {
        Err(error) => error,
        Ok(revealed) => panic!("expected a refusal, got {revealed:?}"),
    }
}

#[test]
fn an_allowed_reveal_returns_the_value_for_sixty_seconds() {
    // provenance: derived from the spec (docs/plans/wave-4.md): expires_at = the Api clock's
    // time at the reveal + 60 s. The clock is fixed, so the expiry is exact.
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    assert!(plan.permission_allowed());
    assert_eq!(
        plan.bytes(),
        72,
        "the mock shows password as 8 characters x 9 bytes"
    );
    assert_eq!(plan.resource_version(), FIXTURE_RESOURCE_VERSION);
    let revealed = wait_ticket(api.reveal(plan, Confirmation::default())).unwrap();
    assert_eq!(revealed.key(), "password");
    assert_eq!(revealed.value().expose(), SENTINEL.as_bytes());
    assert_eq!(
        revealed.expires_at(),
        FixedClock.now() + Duration::from_secs(60)
    );
    assert_eq!(REVEAL_LIFETIME, Duration::from_secs(60));
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 1);
}

#[test]
fn a_changed_epoch_refuses_and_reads_nothing() {
    // provenance: derived from rule A5: a plan is bound to the context epoch it was made in;
    // cancel_pending bumps it (a context or namespace switch does).
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    api.cancel_pending(&ctx("staging-eu"));
    let error = refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    assert_eq!(error.kind, QueryErrorKind::Refused);
    assert_eq!(
        spy.reveals.load(Ordering::SeqCst),
        0,
        "the backend was never asked"
    );
}

#[test]
fn another_contexts_epoch_does_not_refuse() {
    // provenance: derived from rule A5: the epoch is per context.
    let (api, _spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    api.cancel_pending(&ctx("prod-payments"));
    assert!(wait_ticket(api.reveal(plan, Confirmation::default())).is_ok());
}

#[test]
fn a_protected_context_needs_the_exact_typed_name() {
    // provenance: derived from rule A4: protected contexts need the target's name typed
    // exactly, case included, as for Api::confirm.
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let plan = plan_for(&api, "prod-payments");
    assert!(plan.needs_typed_name());
    let error = refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    assert_eq!(error.kind, QueryErrorKind::Refused);
    assert!(
        error.message.contains("payments-gateway-db"),
        "{}",
        error.message
    );

    let plan = plan_for(&api, "prod-payments");
    refusal(wait_ticket(api.reveal(plan, typed("Payments-Gateway-DB"))));
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 0);

    let plan = plan_for(&api, "prod-payments");
    let revealed = wait_ticket(api.reveal(plan, typed("payments-gateway-db"))).unwrap();
    assert_eq!(revealed.value().expose(), SENTINEL.as_bytes());
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 1);
}

#[test]
fn protecting_a_context_after_prepare_still_needs_the_name() {
    // provenance: derived from rule A4: the live flag is checked at reveal time, as in confirm.
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    assert!(!plan.needs_typed_name());
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 0);
}

#[test]
fn a_denied_permission_check_refuses_and_says_so() {
    // provenance: derived from the spec: the dialog shows the permission check; a denied check
    // refuses the read before any value is fetched.
    let (api, spy) = api_with_secrets(&RevealBehavior::Deny("no get on secrets".to_owned()));
    let plan = plan_for(&api, "staging-eu");
    assert!(!plan.permission_allowed());
    assert!(plan.permission_line().contains("denied"));
    let error = refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    assert_eq!(error.kind, QueryErrorKind::Refused);
    assert!(error.message.contains("no get on secrets"));
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 0);
}

#[test]
fn an_allowed_check_says_so_in_the_dialog_line() {
    // provenance: the mock's reveal dialog line, "Permission check: get secrets allowed".
    let (api, _spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    assert_eq!(
        plan.permission_line(),
        "Permission check: get secrets allowed"
    );
}

#[test]
fn a_secret_that_changed_since_the_plan_is_a_conflict_never_the_newer_value() {
    // provenance: derived from rule A5: the read is bound to the plan's resource version; a
    // moved version is Conflict and is not retried.
    let (api, spy) = api_with_secrets(&RevealBehavior::Changed);
    let plan = plan_for(&api, "staging-eu");
    let error = refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    assert_eq!(error.kind, QueryErrorKind::Conflict);
    assert_eq!(
        spy.reveals.load(Ordering::SeqCst),
        1,
        "asked once, not retried"
    );
    assert!(!error.to_string().contains(SENTINEL));
}

#[test]
fn a_key_the_secret_lacks_is_an_error_without_a_value() {
    // provenance: the mock's keys of payments-gateway-db are host, user, password.
    let (api, _spy) = api_with_secrets(&RevealBehavior::Allow);
    let result = wait_ticket(api.prepare_reveal(secret_ref("staging-eu"), "tls.key".to_owned()));
    let Err(error) = result else {
        panic!("expected an error");
    };
    assert!(error.message.contains("tls.key"));
}

#[test]
fn only_a_secret_with_a_namespace_and_key_can_be_revealed() {
    // provenance: derived from the spec: validation happens before any backend call.
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    let mut pod = secret_ref("staging-eu");
    pod.kind = kubecortex_core::ResourceKind::Pod;
    assert!(wait_ticket(api.prepare_reveal(pod, "password".to_owned())).is_err());
    let mut cluster_wide = secret_ref("staging-eu");
    cluster_wide.namespace = None;
    assert!(wait_ticket(api.prepare_reveal(cluster_wide, "password".to_owned())).is_err());
    assert!(wait_ticket(api.prepare_reveal(secret_ref("staging-eu"), String::new())).is_err());
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 0);
}

#[test]
fn no_value_appears_in_a_plan_a_revealed_or_an_error() {
    // provenance: derived from rule D7: the value is in no Debug, no Display and no error.
    let (api, _spy) = api_with_secrets(&RevealBehavior::Allow);
    let plan = plan_for(&api, "staging-eu");
    let plan_text = format!("{plan:?} {} {}", plan.effect(), plan.permission_line());
    assert!(!plan_text.contains(SENTINEL), "{plan_text}");

    let revealed = wait_ticket(api.reveal(plan, Confirmation::default())).unwrap();
    let text = format!("{revealed:?}");
    assert!(!text.contains(SENTINEL), "{text}");
    assert!(text.contains("<hidden>"));

    // Every failure path, with the value scripted: none may echo it.
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    let plan = plan_for(&api, "staging-eu");
    let refused = refusal(wait_ticket(api.reveal(plan, typed("x"))));
    let (api, _spy) = api_with_secrets(&RevealBehavior::Changed);
    let plan = plan_for(&api, "staging-eu");
    let conflict = refusal(wait_ticket(api.reveal(plan, Confirmation::default())));
    for error in [refused, conflict] {
        let text = format!("{error:?} {error}");
        assert!(!text.contains(SENTINEL), "{text}");
    }
}

#[test]
fn revealing_twice_reads_twice_and_each_value_is_independent() {
    // provenance: derived from rule A4: a plan is consumed by its reveal (it is moved), so a
    // second reveal needs a second prepare and a second confirmation.
    let (api, spy) = api_with_secrets(&RevealBehavior::Allow);
    for _ in 0..2 {
        let plan = plan_for(&api, "staging-eu");
        assert!(wait_ticket(api.reveal(plan, Confirmation::default())).is_ok());
    }
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 2);
}
