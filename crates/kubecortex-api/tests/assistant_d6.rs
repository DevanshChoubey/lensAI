//! H7, D6 at the `Api` level: the model is contacted only by `assistant_send`, `assistant_models`
//! and `assistant_test`, each on a user action, and never by anything else the app does. A
//! recording fixture provider counts every call that reaches it.
//!
//! Provenance: derived from rule D6 and the Wave 7 plan ("The model is contacted only on Send or
//! Ask why (D6), plus the two Settings buttons ... No background calls, no automatic retry,
//! nothing at startup"), read 2026-11-29. The app-level counterpart is in kubecortex-app
//! (`tests_d6_assistant.rs`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "clippy.toml lets tests unwrap, expect, panic and index; this binary's helpers sit outside #[test] functions, which that setting does not reach"
)]

mod assistant_common;

use assistant_common::{Cluster, finish, pod, prod, rig, staging, wait};
use kubecortex_api::{
    ApiKey, AssistantInput, FixtureAuthenticator, FixtureScript, FixtureSignIn, TurnPoll,
};
use kubecortex_core::{
    Action, AssistantError, ConversationId, LockState, LockWhy, NamespaceScope, Proposal,
    ProposalId, ProposalKind,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn message(text: &str) -> AssistantInput {
    AssistantInput::Message(text.to_owned())
}

#[test]
fn watches_context_switches_settings_keychain_actions_and_the_lock_make_no_call_then_send_does() {
    let (api, handle, _spy) = rig(FixtureScript::AnswerAndProposal, &Cluster::default());
    let api = api.with_authenticator(Arc::new(FixtureAuthenticator::new([FixtureSignIn::Accept])));

    // Watches delivering on two contexts.
    // The rig's scenario scripts no namespace rows, so this watch stays open but silent.
    let silent_namespaces = api.watch_namespaces(&staging());
    let pods = api.watch_pods(&staging(), NamespaceScope::All);
    let other = api.watch_pods(&prod(), NamespaceScope::All);
    let deadline = Instant::now() + Duration::from_secs(5);
    while pods.latest().is_none() || other.latest().is_none() {
        assert!(Instant::now() < deadline, "the watches never delivered");
        std::thread::sleep(Duration::from_millis(2));
    }
    // Contexts, status and settings.
    assert!(wait(api.list_contexts()).is_ok());
    let _ = api.assistant_status();
    api.settings_store()
        .update(|s| s.assistant.model = Some("example-small".to_owned()))
        .expect("settings");
    // Keychain: check, save, remove.
    let _ = wait(api.check_keychain());
    let key = ApiKey::new("sk-test-H7-CANARY-D6-0001".to_owned()).expect("a key");
    assert!(wait(api.save_key(key)).is_ok());
    assert!(wait(api.remove_key()).is_ok());
    // Prepare an action, switch context (cancel pending), mark protected and back.
    let plan = wait(api.prepare(
        Action::DeletePod,
        pod(&staging(), "payments-gateway-injected"),
    ));
    assert!(plan.is_ok());
    api.cancel_pending(&staging());
    api.set_protected(&staging(), true).unwrap();
    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `set_protected(.., false)` cleared the flag; now that is refused,
    // so the flag is cleared through `turn_off_production` with the name typed.
    api.turn_off_production(&staging(), staging().as_str())
        .unwrap();
    // A review of a proposal this session never made.
    let forged = Proposal {
        id: ProposalId(77),
        conversation: ConversationId(1),
        context: staging(),
        namespace: Some("payments".to_owned()),
        kind: ProposalKind::DeletePod(pod(&staging(), "payments-gateway-injected")),
        title: "Delete the pod".to_owned(),
        why: "forged".to_owned(),
        proposed_at: std::time::UNIX_EPOCH,
    };
    let _ = wait(api.review_proposal(&forged, &staging()));
    // Lock; a send while locked, a send with a conversation of another context; unlock.
    assert!(matches!(api.lock(LockWhy::Idle), LockState::Locked { .. }));
    let mut locked = api.assistant_send(None, &staging(), message("hello"));
    assert_eq!(
        finish(&mut locked),
        TurnPoll::Failed(AssistantError::Locked)
    );
    assert_eq!(wait(api.request_unlock()), LockState::Unlocked);
    let mut wrong = api.assistant_send(Some(ConversationId(999)), &staging(), message("hello"));
    assert_eq!(
        finish(&mut wrong),
        TurnPoll::Failed(AssistantError::WrongContext)
    );
    // Let any stray background work run.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        handle.calls(),
        0,
        "nothing but a user action may reach the model"
    );
    assert_eq!(handle.requests().len(), 0);

    // Now the user presses Send.
    let mut ticket = api.assistant_send(None, &staging(), message("why?"));
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    assert!(handle.calls() >= 1);
    drop((silent_namespaces, pods, other));
}

#[test]
fn a_failed_turn_is_not_retried_in_the_background() {
    // derived: the plan's "no automatic retry" and the mock's rate-limited state ("Nothing is
    // retried automatically"): after a 429 with a 40 s wait, a 401 and an unreachable host, the
    // provider has been called once each and stays at one.
    for script in [
        FixtureScript::RateLimited,
        FixtureScript::KeyRejected,
        FixtureScript::Unreachable,
    ] {
        let (api, handle, _spy) = rig(script, &Cluster::default());
        let mut ticket = api.assistant_send(None, &staging(), message("why?"));
        assert!(
            matches!(finish(&mut ticket), TurnPoll::Failed(_)),
            "{script:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(handle.calls(), 1, "{script:?}");
    }
}

#[test]
fn stopping_a_turn_makes_no_further_call_even_when_its_read_is_released() {
    // derived: D4 and the plan ("Stop cancels the request and its reads"): the reading script
    // waits on its log read; after Stop, releasing the read must not let the turn go on to ask the
    // model again.
    let (api, handle, _spy) = rig(FixtureScript::Reading, &Cluster::default());
    let mut ticket = api.assistant_send(None, &staging(), message("anything wrong?"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.calls() == 0 {
        assert!(Instant::now() < deadline, "the first round never started");
        std::thread::sleep(Duration::from_millis(2));
    }
    ticket.cancel();
    assert_eq!(
        finish(&mut ticket),
        TurnPoll::Failed(AssistantError::Cancelled)
    );
    let calls = handle.calls();
    handle.release();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(handle.calls(), calls);
}
