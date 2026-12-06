//! Tasks C7 and D7 through `Api`: protected contexts from the settings file reach the gate, the
//! lock's guarantees (refuse while locked, unlock only through a sign-in, the typed name
//! unchanged, plans from before stay refused) and the engine's applied display settings.
//!
//! Provenance: derived from `docs/plans/wave-7.md` (Settings, Lock), decisions O1(c) and O7 in
//! `docs/plans/decisions.md`, and rules A4 and A5 in `docs/engineering-rules.md`. The fixture pod
//! `api-1` and its resource version are made-up constants, not observed cluster behaviour.
#![cfg(feature = "fixtures")]

use super::test_support::{api_with, ctx, pod_ref};
use super::test_support_free::wait_ticket;
use crate::lock::{FixtureAuthenticator, FixtureSignIn, SignInProof};
use crate::settings::SettingsStore;
use crate::{ActionBehavior, Api, Confirmation};
use kubecortex_core::{
    Action, ActionOutcome, Density, LockState, LockWhy, Settings, TextSize, WatchReconnect,
    WatchReconnectEffect,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn reason(outcome: ActionOutcome) -> String {
    let ActionOutcome::Cancelled { reason } = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    reason
}

fn locking(script: impl IntoIterator<Item = FixtureSignIn>, store: SettingsStore) -> Api {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.with_settings(Arc::new(store))
        .with_authenticator(Arc::new(FixtureAuthenticator::new(script)))
}

#[test]
fn protected_contexts_in_the_settings_reach_the_gate_and_follow_changes() {
    // provenance: derived from the plan's table (`clusters.protected` replaces
    // `App::with_protected`) and rule A4: a context named there needs the typed target name,
    // with no `set_protected` call, and removing it from the settings lifts the requirement.
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let store = Arc::new(SettingsStore::in_memory(settings));
    let api = api.with_settings(Arc::clone(&store));
    let target = pod_ref("prod-payments");

    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a plan needing the typed name; now a context named in the
    // settings is production and the delete is refused at prepare.
    let error = wait_ticket(api.prepare(Action::DeletePod, target.clone())).unwrap_err();
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);

    // Protecting another context in Settings after a plan was prepared still demands the name.
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(!plan.needs_typed_name());
    store
        .update(|s| {
            s.protected.insert("staging-eu".to_owned());
        })
        .unwrap();
    reason(wait_ticket(api.confirm(plan, Confirmation::default())));

    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `update(|s| s.protected.clear())` lifted the requirement; now the
    // store refuses an update that drops a production context, and each is turned off with its
    // name typed.
    assert!(store.update(|s| s.protected.clear()).is_err());
    assert!(store.is_protected("prod-payments"));
    api.turn_off_production(&ctx("prod-payments"), "prod-payments")
        .unwrap();
    api.turn_off_production(&ctx("staging-eu"), "staging-eu")
        .unwrap();
    let plan = wait_ticket(api.prepare(Action::DeletePod, target)).unwrap();
    assert!(!plan.needs_typed_name());
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
}

#[test]
fn a_manual_mark_and_the_settings_both_protect() {
    // provenance: derived: `set_protected` is additive to the file's list (the `--demo` run and
    // older callers use it), so neither source can lift the other's protection.
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    let mut settings = Settings::default();
    settings.protected.insert("a".to_owned());
    let api = api.with_settings(Arc::new(SettingsStore::in_memory(settings)));
    api.set_protected(&ctx("b"), true).unwrap();
    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `set_protected(.., false)` cleared the flag; now that is refused,
    // and the refusal is asserted.
    assert_eq!(
        api.set_protected(&ctx("a"), false),
        Err(crate::ProductionFlagError::NeedsTypedName { context: ctx("a") })
    );
    assert!(api.gate.is_protected(&ctx("a")));
    assert!(api.gate.is_protected(&ctx("b")));
    assert!(!api.gate.is_protected(&ctx("c")));
}

#[test]
fn the_typed_name_is_unchanged_after_lock_and_unlock() {
    // provenance: derived from the plan's lock section ("the typed-name rule is unchanged"): a
    // protected context still needs the exact name after an unlock, and unlocking grants nothing.
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let api = locking([FixtureSignIn::Accept], SettingsStore::in_memory(settings));
    api.lock(LockWhy::Manual);
    assert_eq!(wait_ticket(api.request_unlock()), LockState::Unlocked);
    let target = pod_ref("prod-payments");
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: the typed name still required, then Done with "api-1"; now
    // the context is still production after the unlock, so the delete is refused at prepare.
    let error = wait_ticket(api.prepare(Action::DeletePod, target)).unwrap_err();
    assert!(error.message.contains("A11"), "{}", error.message);
}

#[test]
fn a_plan_prepared_while_locked_stays_refused_after_unlock() {
    // provenance: derived from A5 (a confirmation is bound to the state it was prepared in): a
    // plan made during the lock must not become valid when the lock opens, so unlock bumps the
    // epoch as lock does.
    let api = locking(
        [FixtureSignIn::Accept],
        SettingsStore::in_memory(Settings::default()),
    );
    api.lock(LockWhy::Idle);
    let during = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert_eq!(wait_ticket(api.request_unlock()), LockState::Unlocked);
    let why = reason(wait_ticket(api.confirm(during, Confirmation::default())));
    assert!(why.contains("changed"), "{why}");
}

#[test]
fn a_cancelled_or_failed_sign_in_keeps_every_change_path_refused() {
    // provenance: derived from the plan: "unlock only with a SignInProof", and a proof comes only
    // from a sign-in that succeeded; cancelled and failed attempts leave the gate locked.
    let api = locking(
        [
            FixtureSignIn::Cancel,
            FixtureSignIn::Fail,
            FixtureSignIn::Accept,
        ],
        SettingsStore::in_memory(Settings::default()),
    );
    api.lock(LockWhy::Manual);
    for _ in 0..2 {
        assert!(wait_ticket(api.request_unlock()).is_locked());
        assert!(api.gate.is_locked());
        assert!(api.lock_state().is_locked());
    }
    assert_eq!(wait_ticket(api.request_unlock()), LockState::Unlocked);
    assert!(!api.gate.is_locked());
}

#[test]
fn locking_twice_keeps_the_first_reason_and_a_proof_unlocks() {
    // provenance: derived from the state machine in the plan: `Locked` is not re-entered, and
    // `unlock(proof)` is the one non-ticket way out. The proof here is made in-crate, which only
    // a test or the authenticator seam can do (`SignInProof::new` is crate-private).
    let api = locking([], SettingsStore::in_memory(Settings::default()));
    let first = api.lock(LockWhy::Idle);
    assert_eq!(api.lock(LockWhy::Manual), first);
    assert_eq!(api.unlock(SignInProof::new()), LockState::Unlocked);
    assert!(!api.gate.is_locked());
    // Unlocking an unlocked app does nothing.
    assert_eq!(api.unlock(SignInProof::new()), LockState::Unlocked);
}

#[test]
fn with_no_system_sign_in_unlock_and_request_do_nothing() {
    // provenance: derived from decision O1(c): with no sign-in the lock state is `Unavailable`
    // and stays so; nothing can lock or unlock.
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    assert_eq!(api.lock_state(), LockState::Unavailable);
    assert_eq!(api.unlock(SignInProof::new()), LockState::Unavailable);
    assert_eq!(wait_ticket(api.request_unlock()), LockState::Unavailable);
    assert!(!api.gate.is_locked());
}

#[test]
fn applied_settings_show_saved_display_choices_and_reconnect_unsupported() {
    // provenance: derived from rule C5 (the UI derives nothing) and A2: text size and density
    // read back as saved; watch reconnect is `Unsupported` with a reason, so the pane disables it.
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    let store = Arc::new(SettingsStore::in_memory(Settings::default()));
    let api = api.with_settings(Arc::clone(&store));
    let before = api.applied_settings();
    assert_eq!(
        (before.text_size, before.density),
        (TextSize::Default, Density::Compact)
    );
    store
        .update(|s| {
            s.text_size = TextSize::Large;
            s.density = Density::Comfortable;
            s.watch_reconnect = WatchReconnect::Secs5;
        })
        .unwrap();
    let after = api.applied_settings();
    assert_eq!(
        (after.text_size, after.density),
        (TextSize::Large, Density::Comfortable)
    );
    assert!(matches!(
        after.watch_reconnect,
        WatchReconnectEffect::Unsupported { .. }
    ));
}
