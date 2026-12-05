//! A stopped turn makes no further model call (rules D4, D6).
//!
//! Found by the adversarial suite: under a loaded full test run, `stopping_a_turn_makes_no_further_call_even_when_its_read_is_released`
//! (kubecortex-api/tests/assistant_d6.rs) once saw a model call after Stop. Aborting the turn's task only
//! takes effect at its next `.await`, so a task still running when Stop lands could reach the next
//! round. This test makes that window certain: the turn is stopped before the driver runs at all.

use super::fixture::{FixtureHandle, FixtureScript};
use super::turn::{TurnInput, TurnShared, drive};
use kubecortex_core::{AssistantError, Clock, ContextId, ConversationId};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::SystemTime;

struct Epoch;

impl Clock for Epoch {
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH
    }
}

fn input(handle: &FixtureHandle) -> TurnInput {
    TurnInput {
        provider: handle.provider(),
        errors: handle.errors(),
        reads: handle.reads(),
        context: ContextId("staging-eu".to_owned()),
        conversation: ConversationId(1),
        history: Vec::new(),
        prompt: "why?".to_owned(),
        logs_allowed: true,
        host: "127.0.0.1:11434".to_owned(),
        clock: Arc::new(Epoch),
        repaint: Arc::new(|| {}),
        proposal_ids: Arc::new(AtomicU64::new(0)),
    }
}

#[test]
fn a_turn_stopped_before_its_next_round_never_calls_the_model() {
    // derived: D4 ("confirmed runs are not cancelled" applies to cluster changes; a turn is a read
    // and Stop ends it) and D6 (the model is contacted only on a user action; after Stop there is
    // none): once the turn has ended, the driver must not start another round, so the provider is
    // called zero times and the turn reports Cancelled.
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let shared = TurnShared::default();
    shared.cancel(AssistantError::Cancelled);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let finished = runtime.block_on(drive(input(&handle), &shared));
    assert_eq!(handle.calls(), 0, "no model call after Stop");
    assert!(
        matches!(finished, Err(AssistantError::Cancelled)),
        "the driver reports the stop"
    );
}
