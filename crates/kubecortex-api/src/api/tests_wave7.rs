//! Tests for the Wave 7 additions on `Api` that stayed after the assistant was removed (Wave 31):
//! the Helm revision binding and the lock. Expected values are derived by hand from the plan
//! (`docs/plans/wave-7.md`) and the mock's lock states (`design/mock/index.html`, read
//! 2026-11-29), never copied from the engine's output. Nothing here touches the network.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support::{api_over_fixture, pod_ref};
use super::test_support_free::{FixedClock, wait_ticket};
use crate::ProposalReview;
use crate::lock::{FixtureAuthenticator, FixtureSignIn};
use crate::{Confirmation, FixtureBackend, HelmScenario};
use kubecortex_core::{
    Action, ActionOutcome, Clock, ContextId, HelmOp, LockState, LockWhy, SignInAttempt,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn base() -> (Api, Arc<super::test_support::Spy>) {
    api_over_fixture(FixtureBackend::demo_with_helm(&HelmScenario::mock()))
}

#[test]
fn a_rollback_is_offered_only_at_the_revision_the_proposal_read() {
    // provenance: derived from the mock ("If the release has moved since, nothing runs"): a plan
    // at revision 16 against a read of 15 is `Moved`; at 15 it is offered; with no read it is
    // refused. The plan is made by hand from the plan's fields.
    use kubecortex_core::{DryRun, PlanChanges, ReleaseRef};
    let plan = |at| {
        crate::HelmPlan::new(
            ReleaseRef {
                context: staging(),
                namespace: "payments".to_owned(),
                name: "payments-gateway".to_owned(),
            },
            HelmOp::Rollback { to: 14 },
            at,
            DryRun::NotOffered {
                reason: "test".to_owned(),
            },
            PlanChanges::Rollback {
                changed: Vec::new(),
                unchanged: 0,
            },
            0,
            false,
        )
    };
    assert!(matches!(
        super::wave7::bind_revision(plan(16), Some(15)),
        ProposalReview::Moved { .. }
    ));
    assert!(matches!(
        super::wave7::bind_revision(plan(15), Some(15)),
        ProposalReview::Helm(_)
    ));
    assert!(matches!(
        super::wave7::bind_revision(plan(15), None),
        ProposalReview::Refused { .. }
    ));
}

fn locking_api() -> (Api, Arc<super::test_support::Spy>) {
    let (api, spy) = base();
    let auth = FixtureAuthenticator::new([
        FixtureSignIn::Cancel,
        FixtureSignIn::Fail,
        FixtureSignIn::Accept,
    ]);
    (api.with_authenticator(Arc::new(auth)), spy)
}

#[test]
fn the_lock_walks_cancelled_failed_then_unlocked() {
    // provenance: observed in the mock's lock states (after idle, Ctrl+L, sign-in cancelled,
    // sign-in failed, no system sign-in): each attempt's result stays on the locked state.
    let (api, _spy) = locking_api();
    assert_eq!(api.lock_state(), LockState::Unlocked);
    let at = FixedClock.now();
    assert_eq!(
        api.lock(LockWhy::Idle),
        LockState::Locked {
            why: LockWhy::Idle,
            at,
            attempt: SignInAttempt::None
        }
    );
    let attempt = |a| LockState::Locked {
        why: LockWhy::Idle,
        at,
        attempt: a,
    };
    assert_eq!(
        wait_ticket(api.request_unlock()),
        attempt(SignInAttempt::Cancelled)
    );
    assert_eq!(
        wait_ticket(api.request_unlock()),
        attempt(SignInAttempt::Failed)
    );
    assert_eq!(wait_ticket(api.request_unlock()), LockState::Unlocked);
    assert_eq!(api.lock_state(), LockState::Unlocked);
}

#[test]
fn with_no_system_sign_in_the_lock_is_unavailable_and_locks_nothing() {
    // provenance: derived from Wave 7 decision O1(c) and the mock's "no system sign-in" state.
    let (api, _spy) = base();
    assert_eq!(api.lock_state(), LockState::Unavailable);
    assert_eq!(api.lock(LockWhy::Manual), LockState::Unavailable);
    assert!(!api.gate.is_locked());
}

#[test]
fn while_locked_every_change_path_refuses_and_a_plan_from_before_stays_refused_after() {
    // provenance: derived from the lock rule and the advisor's review (2026-11-29): the lock
    // refuses at the one gate, and a plan prepared before the lock is also refused after unlock,
    // because locking bumps the generation folded into every epoch.
    let (api, spy) = locking_api();
    let mut target = pod_ref("staging-eu");
    target.name = "payments-gateway-66b4d7c8f-lm5sd".to_owned();
    let before = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap();
    let release = kubecortex_core::ReleaseRef {
        context: staging(),
        namespace: "payments".to_owned(),
        name: "payments-gateway".to_owned(),
    };
    let helm_before = wait_ticket(api.prepare_helm(&release, HelmOp::Rollback { to: 14 })).unwrap();
    let values = wait_ticket(api.prepare_reveal_values(&release, 15)).unwrap();
    api.lock(LockWhy::Manual);
    let during = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap();
    let ActionOutcome::Cancelled { reason } =
        wait_ticket(api.confirm(during, Confirmation::default()))
    else {
        panic!("expected a refusal while locked");
    };
    assert!(reason.contains("locked"), "{reason}");
    let helm_during = wait_ticket(api.prepare_helm(&release, HelmOp::Rollback { to: 14 })).unwrap();
    let outcome = wait_ticket(api.run_helm_op(helm_during, Confirmation::default()));
    assert!(matches!(
        outcome,
        kubecortex_core::HelmOutcome::Cancelled { .. }
    ));
    let values_during = wait_ticket(api.prepare_reveal_values(&release, 15)).unwrap();
    let revealed = wait_ticket(api.reveal_values(values_during, Confirmation::default()));
    assert!(revealed.is_err());
    // unlock; the plans prepared before the lock still refuse.
    wait_ticket(api.request_unlock());
    wait_ticket(api.request_unlock());
    wait_ticket(api.request_unlock());
    assert_eq!(api.lock_state(), LockState::Unlocked);
    assert!(matches!(
        wait_ticket(api.confirm(before, Confirmation::default())),
        ActionOutcome::Cancelled { .. }
    ));
    assert!(matches!(
        wait_ticket(api.run_helm_op(helm_before, Confirmation::default())),
        kubecortex_core::HelmOutcome::Cancelled { .. }
    ));
    assert!(wait_ticket(api.reveal_values(values, Confirmation::default())).is_err());
    assert_eq!(spy.executes.load(std::sync::atomic::Ordering::SeqCst), 0);
}
