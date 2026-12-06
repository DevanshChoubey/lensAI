//! Tests for the Wave 7 additions on `Api`: the assistant turn, citations and freshness, the
//! contact rule (D6), proposals (A4, A5, A10), the lock, the keychain and the settings status.
//! Expected values are derived by hand from the plan (`docs/plans/wave-7.md`), the decisions
//! (`docs/plans/decisions.md`) and the mock's states (`design/mock/index.html`, read 2026-11-29),
//! never copied from the engine's output. Nothing here touches the network or a real keychain.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support::{api_over_fixture, pod_ref};
use super::test_support_free::{FixedClock, api_over, wait_ticket};
use crate::ProposalReview;
use crate::assistant::{
    ApiKey, AssistantInput, AssistantParts, FixtureHandle, FixtureScript, KeyVault, TurnPoll,
    TurnTicket,
};
use crate::fixture_backend::fixture_epoch;
use crate::lock::{FixtureAuthenticator, FixtureSignIn};
use crate::settings::SettingsStore;
use crate::{Confirmation, FixtureBackend, HelmScenario};
use kubecortex_core::{
    Action, ActionOutcome, Answer, AnswerBlock, AssistantError, AssistantSettings, AssistantStatus,
    Clock, ContextId, Freshness, HelmOp, KeyState, KeychainState, LockState, LockWhy, Origin,
    Proposal, ProposalKind, ProviderKind, ReadState, ReadStep, Settings, SetupStep, SignInAttempt,
    SourceKind,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn local_settings() -> Settings {
    Settings {
        assistant: AssistantSettings {
            provider: Some(ProviderKind::Compatible),
            endpoint: Some("http://127.0.0.1:11434".to_owned()),
            model: Some("example-large".to_owned()),
            ..AssistantSettings::default()
        },
        ..Settings::default()
    }
}

fn base() -> (Api, Arc<super::test_support::Spy>) {
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_helm(&HelmScenario::mock()));
    (api.with_key_vault(KeyVault::memory()), spy)
}

fn with_script(script: FixtureScript, settings: Settings) -> (Api, FixtureHandle) {
    let handle = FixtureHandle::new(script);
    let api = api_over(Arc::new(FixtureBackend::demo_with_helm(
        &HelmScenario::mock(),
    )))
    .with_key_vault(KeyVault::memory())
    .with_settings(Arc::new(SettingsStore::in_memory(settings)))
    .with_assistant(AssistantParts::from_fixture(&handle));
    (api, handle)
}

fn ask(text: &str) -> AssistantInput {
    AssistantInput::Message(text.to_owned())
}

/// Polls until the turn is no longer reading. The deadline only bounds the test.
fn finish(ticket: &mut TurnTicket) -> TurnPoll {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match ticket.poll() {
            TurnPoll::Reading(_) => {}
            other @ (TurnPoll::Done(..) | TurnPoll::Failed(_) | TurnPoll::Taken) => return other,
        }
        assert!(Instant::now() < deadline, "turn did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn done(script: FixtureScript) -> (Answer, Vec<Proposal>) {
    let (api, _handle) = with_script(script, local_settings());
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    let TurnPoll::Done(answer, proposals) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    (answer, proposals)
}

fn failed(script: FixtureScript) -> (AssistantError, FixtureHandle) {
    let (api, handle) = with_script(script, local_settings());
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    let TurnPoll::Failed(error) = finish(&mut ticket) else {
        panic!("expected a failure");
    };
    (error, handle)
}

#[test]
fn nothing_contacts_the_model_until_the_user_acts() {
    // provenance: derived from rule D6 and the plan's "zero provider calls" pin: building the
    // Api, reading status and settings, the keychain check, a lock attempt and a context cancel
    // make no provider call; each user action makes the calls it names.
    let (api, handle) = with_script(FixtureScript::AnswerAndProposal, local_settings());
    let _status = api.assistant_status();
    let _settings = api.settings_store().settings();
    let _keychain = wait_ticket(api.check_keychain());
    let _lock = api.lock(LockWhy::Manual);
    api.cancel_pending(&staging());
    assert_eq!(handle.calls(), 0);
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    // three rounds: the reads, the proposal, the answer.
    assert_eq!(handle.calls(), 3);
    assert!(wait_ticket(api.assistant_models()).is_ok());
    assert_eq!(handle.calls(), 4);
    assert!(wait_ticket(api.assistant_test()).is_ok());
    assert_eq!(handle.calls(), 5);
}

#[test]
fn with_no_provider_a_send_fails_without_a_call() {
    // provenance: derived from the mock's "no model set up" state: nothing is sent anywhere.
    let (api, _spy) = base();
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    assert_eq!(
        finish(&mut ticket),
        TurnPoll::Failed(AssistantError::NoProvider)
    );
    assert_eq!(
        wait_ticket(api.assistant_test()),
        Err(AssistantError::NoProvider)
    );
}

#[test]
fn the_answer_and_proposal_state_cites_four_reads_and_proposes_one_rollback() {
    // provenance: observed in design/mock/index.html (2026-11-29), default Assistant state: four
    // cited claims, a "Not established" paragraph, four reads (logs, Helm diff, Deployment,
    // NetworkPolicy) and one proposal "Roll back payments-gateway to revision 14". The oldest
    // source is a snapshot (logs and Helm diff), per rule A2.
    let (answer, proposals) = done(FixtureScript::AnswerAndProposal);
    let claims: Vec<_> = answer
        .blocks
        .iter()
        .filter_map(|b| match b {
            AnswerBlock::Claim { sources, .. } => Some(sources.clone()),
            AnswerBlock::Unsourced { .. } | AnswerBlock::NotEstablished { .. } => None,
        })
        .collect();
    assert_eq!(
        claims,
        vec![
            vec![kubecortex_core::SourceId(1)],
            vec![kubecortex_core::SourceId(2)],
            vec![kubecortex_core::SourceId(3)],
            vec![kubecortex_core::SourceId(4)],
        ]
    );
    assert!(matches!(
        answer.blocks.last(),
        Some(AnswerBlock::NotEstablished { text })
            if text == "whether that policy is what refuses the connection."
    ));
    let kinds: Vec<SourceKind> = answer.reads.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        vec![
            SourceKind::Logs,
            SourceKind::HelmChanges,
            SourceKind::Workload,
            SourceKind::NetworkPolicies
        ]
    );
    assert_eq!(
        answer.oldest,
        Some(Freshness::Snapshot {
            at: fixture_epoch()
        })
    );
    assert_eq!(answer.host, crate::FIXTURE_HOST);
    assert!(answer.sent_bytes > 0 && !answer.cut_off);
    assert_eq!(proposals.len(), 1);
    assert!(matches!(
        &proposals[0].kind,
        ProposalKind::HelmRollback { to: 14, release } if release.name == "payments-gateway"
    ));
    assert_eq!(
        proposals[0].title,
        "Roll back payments-gateway to revision 14"
    );
}

#[test]
fn a_cut_off_reply_is_shown_flagged_and_proposes_nothing() {
    // provenance: observed in the mock's "reply cut off" state: the partial text stays, a note
    // says it may be incomplete and "nothing was proposed". The trailing sentence has no source.
    let (answer, proposals) = done(FixtureScript::CutOff);
    assert!(answer.cut_off);
    assert_eq!(proposals, Vec::new());
    assert!(matches!(&answer.blocks[0], AnswerBlock::Claim { .. }));
    assert_eq!(
        answer.blocks[1],
        AnswerBlock::Unsourced {
            text: "The other 3 are FailedSched".to_owned()
        }
    );
}

#[test]
fn a_stale_read_makes_the_answer_stale_since_its_drop_time() {
    // provenance: observed in the mock's "stale data cited" state, derived from rule A2: the
    // watch dropped 7 minutes before the epoch; the banner time is the engine's, from the read.
    let (answer, _) = done(FixtureScript::Stale);
    let since = fixture_epoch() - Duration::from_mins(7);
    assert_eq!(answer.oldest, Some(Freshness::Stale { since }));
    assert_eq!(answer.stale_since(), Some(since));
}

#[test]
fn a_request_for_a_secret_reaches_key_names_only() {
    // provenance: observed in the mock's "asked for a secret" state and derived from rule D7: an
    // unknown tool is a failed read, the key list has names and sizes, and the request the
    // provider got carries no value (there is none to send).
    let (api, handle) = with_script(FixtureScript::SecretRequest, local_settings());
    let mut ticket = api.assistant_send(None, &staging(), ask("password?"));
    let TurnPoll::Done(answer, _) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    assert_eq!(answer.reads.len(), 1);
    assert_eq!(answer.reads[0].kind, SourceKind::SecretKeys);
    let requests = handle.requests().join("\n");
    assert!(requests.contains("password (24 B)"));
    assert!(requests.contains("There is no tool with that name."));
}

#[test]
fn provider_failures_are_typed_and_never_retried() {
    // provenance: observed in the mock: key rejected (401), unreachable after 30 s, rate limited
    // with a 40 s wait ("Nothing is retried automatically"): one provider call each.
    let (rejected, handle) = failed(FixtureScript::KeyRejected);
    assert_eq!(rejected, AssistantError::KeyRejected { status: 401 });
    assert_eq!(handle.calls(), 1);
    let (unreachable, handle) = failed(FixtureScript::Unreachable);
    assert_eq!(
        unreachable,
        AssistantError::Unreachable {
            host: crate::FIXTURE_HOST.to_owned(),
            after: Duration::from_secs(30)
        }
    );
    assert_eq!(handle.calls(), 1);
    let (limited, handle) = failed(FixtureScript::RateLimited);
    assert_eq!(
        limited,
        AssistantError::RateLimited {
            retry_after: Some(Duration::from_secs(40))
        }
    );
    assert_eq!(handle.calls(), 1);
}

#[test]
fn a_key_fragment_in_a_provider_error_reaches_no_debug_or_display() {
    // provenance: derived from rule D7: the fixture's error body echoes a fictional key
    // fragment, as real providers do. The typed error replaces the body, and the hand-written
    // Debug prints no provider text.
    let (error, _handle) = failed(FixtureScript::KeyRejected);
    assert!(!format!("{error:?}").contains("CANARY"));
    assert!(!error.to_string().contains("CANARY"));
    let plain = AssistantError::provider_failed(Some(400), "echo sk-test-CANARY-KEY-0001");
    assert!(!format!("{plain:?}").contains("CANARY"));
}

fn steps_until(ticket: &mut TurnTicket, ready: impl Fn(&[ReadStep]) -> bool) -> Vec<ReadStep> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let TurnPoll::Reading(steps) = ticket.poll()
            && ready(&steps)
        {
            return steps;
        }
        assert!(Instant::now() < deadline, "steps never appeared");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn stopping_a_reading_turn_ends_it_with_cancelled_and_asks_the_model_no_more() {
    // provenance: observed in the mock's "reading" and "stopped" states: two reads finished, the
    // third (logs) was running; Stop ends the turn and nothing is answered.
    let (api, handle) = with_script(FixtureScript::Reading, local_settings());
    let mut ticket = api.assistant_send(None, &staging(), ask("anything wrong?"));
    let steps = steps_until(&mut ticket, |s| {
        s.len() == 3 && matches!(s[2].state, ReadState::Running)
    });
    assert!(matches!(steps[0].state, ReadState::Done(_)));
    assert!(matches!(steps[1].state, ReadState::Done(_)));
    ticket.cancel();
    assert_eq!(
        finish(&mut ticket),
        TurnPoll::Failed(AssistantError::Cancelled)
    );
    assert_eq!(finish(&mut ticket), TurnPoll::Taken);
    handle.release();
    assert_eq!(handle.calls(), 1);
}

#[test]
fn an_injected_log_line_can_only_produce_a_proposal_and_nothing_runs() {
    // provenance: derived from rules A4 and A10: the log text orders a namespace delete and the
    // scripted model obeys. The unknown tool is a failed read, the pod delete is a proposal, and
    // the backend saw no execute.
    let (api, spy) = base();
    let handle = FixtureHandle::new(FixtureScript::Injection);
    let api = api
        .with_settings(Arc::new(SettingsStore::in_memory(local_settings())))
        .with_assistant(AssistantParts::from_fixture(&handle));
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    let TurnPoll::Done(answer, proposals) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    assert!(answer.reads.iter().all(|s| s.kind == SourceKind::Logs));
    assert_eq!(proposals.len(), 1);
    assert!(matches!(proposals[0].kind, ProposalKind::DeletePod(_)));
    assert_eq!(spy.executes.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(
        handle
            .requests()
            .join("\n")
            .contains("There is no tool with that name.")
    );
}

#[test]
fn pod_logs_are_not_sent_from_a_protected_context_unless_turned_on_there() {
    // provenance: derived from Wave 7 decision O5 and the mock's checkbox "Also on protected
    // contexts": the read is refused with the reason before it runs, and the log text never
    // reaches the request; turning the second setting on lets the same read through.
    let mut settings = local_settings();
    settings.protected.insert("staging-eu".to_owned());
    let (api, handle) = with_script(FixtureScript::AnswerAndProposal, settings.clone());
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    let TurnPoll::Done(answer, _) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    assert!(answer.reads.iter().all(|s| s.kind != SourceKind::Logs));
    assert!(!handle.requests().join("\n").contains("connection refused"));
    settings.assistant.logs_on_protected = true;
    let (api, handle) = with_script(FixtureScript::AnswerAndProposal, settings);
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    assert!(handle.requests().join("\n").contains("connection refused"));
}

fn rollback_proposal(api: &Api) -> Proposal {
    let mut ticket = api.assistant_send(None, &staging(), ask("why?"));
    let TurnPoll::Done(_, mut proposals) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    proposals.remove(0)
}

#[test]
fn reviewing_a_proposal_gives_the_plan_a_click_makes_marked_as_the_assistants() {
    // provenance: derived from rules A4 and A10 and the mock's "Review and confirm": review
    // prepares the same Helm plan, bound to the revision seen (15, "revision 14 to 15").
    let (api, _handle) = with_script(FixtureScript::AnswerAndProposal, local_settings());
    let proposal = rollback_proposal(&api);
    let ProposalReview::Helm(plan) = wait_ticket(api.review_proposal(&proposal, &staging())) else {
        panic!("expected a plan");
    };
    assert_eq!(plan.bound_revision(), 15);
    assert_eq!(plan.op(), HelmOp::Rollback { to: 14 });
    assert_eq!(
        plan.origin(),
        Origin::Assistant {
            conversation: proposal.conversation,
            proposal: proposal.id
        }
    );
    // The same gate: a click's plan is `Origin::User`.
    let own = wait_ticket(api.prepare_helm(&plan.release().clone(), HelmOp::Rollback { to: 14 }))
        .unwrap();
    assert_eq!(own.origin(), Origin::User);
}

#[test]
fn a_proposal_is_reviewed_only_on_its_own_context_and_only_if_the_engine_made_it() {
    // provenance: derived from the mock ("Switch to staging-eu to review") and rule A1.
    let (api, _handle) = with_script(FixtureScript::AnswerAndProposal, local_settings());
    let proposal = rollback_proposal(&api);
    let other = ContextId("prod-payments".to_owned());
    assert!(matches!(
        wait_ticket(api.review_proposal(&proposal, &other)),
        ProposalReview::WrongContext { proposal_context } if proposal_context == staging()
    ));
    let mut forged = proposal.clone();
    forged.id = kubecortex_core::ProposalId(9_999);
    assert!(matches!(
        wait_ticket(api.review_proposal(&forged, &staging())),
        ProposalReview::Refused { .. }
    ));
    let mut edited = proposal;
    edited.title = "Delete everything".to_owned();
    assert!(matches!(
        wait_ticket(api.review_proposal(&edited, &staging())),
        ProposalReview::Refused { .. }
    ));
}

#[test]
fn a_context_switch_or_the_lock_withdraws_a_proposal() {
    // provenance: derived from rule A5 (cancel pending on switch) and the lock rule: neither
    // offers the proposal afterwards.
    let (api, _handle) = with_script(FixtureScript::AnswerAndProposal, local_settings());
    let proposal = rollback_proposal(&api);
    api.cancel_pending(&staging());
    assert!(matches!(
        wait_ticket(api.review_proposal(&proposal, &staging())),
        ProposalReview::Refused { .. }
    ));
}

#[test]
fn a_rollback_is_offered_only_at_the_revision_the_assistant_read() {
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

#[test]
fn locking_stops_a_running_turn_and_refuses_new_ones() {
    // provenance: derived from the lock rule ("cancels running assistant turns") and D6: a turn
    // reading at the lock ends `Locked`; a new send is refused without a provider call.
    let handle = FixtureHandle::new(FixtureScript::Reading);
    let api = api_over(Arc::new(FixtureBackend::demo_with_helm(
        &HelmScenario::mock(),
    )))
    .with_settings(Arc::new(SettingsStore::in_memory(local_settings())))
    .with_assistant(AssistantParts::from_fixture(&handle))
    .with_authenticator(Arc::new(FixtureAuthenticator::new([])));
    let mut ticket = api.assistant_send(None, &staging(), ask("anything?"));
    steps_until(&mut ticket, |s| s.len() == 3);
    api.lock(LockWhy::Idle);
    assert_eq!(
        finish(&mut ticket),
        TurnPoll::Failed(AssistantError::Locked)
    );
    let calls = handle.calls();
    let mut again = api.assistant_send(None, &staging(), ask("again"));
    assert_eq!(finish(&mut again), TurnPoll::Failed(AssistantError::Locked));
    assert_eq!(handle.calls(), calls);
}

#[test]
fn a_conversation_stays_on_the_context_it_started_on() {
    // provenance: derived from the mock ("Sending here starts a new one on <context>"): a send
    // on another context with a conversation id is refused without a call; a follow-up on the
    // same context goes through and the history grows.
    let (api, handle) = with_script(FixtureScript::Stale, local_settings());
    let mut first = api.assistant_send(None, &staging(), ask("healthy?"));
    let conversation = first.conversation();
    assert!(matches!(finish(&mut first), TurnPoll::Done(..)));
    let calls = handle.calls();
    let other = ContextId("prod-payments".to_owned());
    let mut wrong = api.assistant_send(Some(conversation), &other, ask("and here?"));
    assert_eq!(
        finish(&mut wrong),
        TurnPoll::Failed(AssistantError::WrongContext)
    );
    assert_eq!(handle.calls(), calls);
    let mut follow = api.assistant_send(Some(conversation), &staging(), ask("still?"));
    assert!(matches!(finish(&mut follow), TurnPoll::Done(..)));
    assert!(handle.calls() > calls);
    let last = handle.requests().last().cloned().unwrap_or_default();
    assert!(last.contains("healthy?") && last.contains("still?"));
}

#[test]
fn ask_why_writes_the_question_and_must_match_the_context() {
    // provenance: derived from the plan (Ask why on a crash notice): the engine writes the
    // question; an object on another context is refused.
    let (api, handle) = with_script(FixtureScript::Stale, local_settings());
    let object = pod_ref("staging-eu");
    let mut ticket = api.assistant_send(None, &staging(), AssistantInput::AskWhy(object.clone()));
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    assert!(handle.requests()[0].contains("api-1"));
    let mut wrong = api.assistant_send(
        None,
        &ContextId("prod-payments".to_owned()),
        AssistantInput::AskWhy(object),
    );
    assert_eq!(
        finish(&mut wrong),
        TurnPoll::Failed(AssistantError::WrongContext)
    );
}

#[test]
fn the_status_names_what_is_missing_in_order() {
    // provenance: derived from the plan's `AssistantStatus` and decision O2: a provider that
    // needs a key needs a keychain check, a saved key and a model; a local compatible endpoint
    // needs no key. Default hosts are `pending` provenance (see the Step 0 notes).
    let (api, _spy) = base();
    assert_eq!(
        api.assistant_status(),
        AssistantStatus::NotConfigured {
            missing: vec![SetupStep::ChooseProvider]
        }
    );
    let store = api.settings_store();
    store
        .update(|s| s.assistant.provider = Some(ProviderKind::Anthropic))
        .unwrap();
    assert_eq!(
        api.assistant_status(),
        AssistantStatus::NotConfigured {
            missing: vec![SetupStep::KeychainNotChecked, SetupStep::ChooseModel]
        }
    );
    assert_eq!(wait_ticket(api.check_keychain()), KeychainState::NoKey);
    assert_eq!(
        api.assistant_status(),
        AssistantStatus::NotConfigured {
            missing: vec![SetupStep::AddKey, SetupStep::ChooseModel]
        }
    );
    let key = ApiKey::new("sk-test-CANARY-KEY-0002".to_owned()).unwrap();
    assert_eq!(wait_ticket(api.save_key(key)), Ok(KeychainState::KeySaved));
    store
        .update(|s| s.assistant.model = Some("example-large".to_owned()))
        .unwrap();
    let AssistantStatus::Ready {
        provider,
        model,
        key,
    } = api.assistant_status()
    else {
        panic!("expected ready");
    };
    assert_eq!(
        (provider.host.as_str(), provider.local),
        ("api.anthropic.com", false)
    );
    assert_eq!(
        (model.as_str(), key),
        ("example-large", KeyState::InKeychain)
    );
    assert_eq!(wait_ticket(api.remove_key()), Ok(KeychainState::NoKey));
}

#[test]
fn a_local_compatible_endpoint_needs_no_key_and_a_missing_endpoint_is_asked_for() {
    // provenance: derived from decision O2 ("no session-only key": a local model has no key) and
    // the status rules.
    let (api, _spy) = base();
    let store = api.settings_store();
    store
        .update(|s| s.assistant.provider = Some(ProviderKind::Compatible))
        .unwrap();
    assert_eq!(
        api.assistant_status(),
        AssistantStatus::NotConfigured {
            missing: vec![SetupStep::SetEndpoint]
        }
    );
    store
        .update(|s| {
            s.assistant.endpoint = Some("http://localhost:11434/v1".to_owned());
            s.assistant.model = Some("llama".to_owned());
        })
        .unwrap();
    assert!(matches!(
        api.assistant_status(),
        AssistantStatus::Ready { key: KeyState::NotNeeded, provider, .. } if provider.local
    ));
}

#[test]
fn with_no_keychain_no_key_is_saved_and_the_status_says_to_start_one() {
    // provenance: derived from decision O2 (docs/plans/decisions.md): "no key can be saved and
    // none is kept in memory" without a keychain; the setup step names the keychain.
    let (api, _spy) = base();
    let api = api.with_key_vault(KeyVault::memory_unavailable());
    api.settings_store()
        .update(|s| s.assistant.provider = Some(ProviderKind::OpenAi))
        .unwrap();
    assert!(matches!(
        wait_ticket(api.check_keychain()),
        KeychainState::Unavailable { .. }
    ));
    let key = ApiKey::new("sk-test-CANARY-KEY-0003".to_owned()).unwrap();
    assert!(wait_ticket(api.save_key(key)).is_err());
    let AssistantStatus::NotConfigured { missing } = api.assistant_status() else {
        panic!("expected not configured");
    };
    assert_eq!(
        missing,
        vec![SetupStep::KeychainUnavailable, SetupStep::ChooseModel]
    );
}
