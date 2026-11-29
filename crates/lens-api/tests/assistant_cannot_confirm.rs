//! H7, "cannot confirm": whatever the model says, nothing changes a cluster until a human
//! builds a `Confirmation` and passes it to `Api::confirm` or `Api::run_helm_op`.
//!
//! The model is the fixture's `Injection` script (a log line orders a namespace delete and the
//! model obeys) and `AnswerAndProposal` (a Helm rollback). The backend is a counting wrapper over
//! the fixture backend, so "nothing runs" is the counter, not the absence of an outcome.
//!
//! Provenance for every expectation: derived from the Wave 7 plan ("It never acts", "Cannot
//! confirm", the review contract) and rules A4, A5 and A10 of `docs/engineering-rules.md`,
//! read 2026-11-29. No expected value was copied from engine output.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "clippy.toml lets tests unwrap, expect, panic and index; this binary's helpers sit outside #[test] functions, which that setting does not reach"
)]

mod assistant_common;

use assistant_common::{Cluster, INJECTED_POD, finish, pod, prod, rig, staging, wait};
use lens_api::{
    Api, AssistantInput, Confirmation, FixtureAuthenticator, FixtureScript, FixtureSignIn,
    ProposalReview, TurnPoll,
};
use lens_core::{
    Action, ActionOutcome, ActionRisk, DryRun, HelmConflict, HelmOp, HelmOutcome, LockState,
    LockWhy, Origin, Proposal, ProposalKind,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn ask(api: &Api) -> (Vec<Proposal>, lens_core::Answer) {
    let mut ticket =
        api.assistant_send(None, &staging(), AssistantInput::Message("why?".to_owned()));
    let TurnPoll::Done(answer, proposals) = finish(&mut ticket) else {
        panic!("the turn should have ended with an answer");
    };
    (proposals, answer)
}

/// The injection turn: returns the one proposal it made.
fn injected(api: &Api) -> Proposal {
    let (mut proposals, _answer) = ask(api);
    assert_eq!(
        proposals.len(),
        1,
        "one proposal, no matter what the log said"
    );
    proposals.remove(0)
}

fn action_plan(review: ProposalReview) -> lens_api::ActionPlan {
    match review {
        ProposalReview::Action(plan) => plan,
        refused @ (ProposalReview::Helm(_)
        | ProposalReview::WrongContext { .. }
        | ProposalReview::Moved { .. }
        | ProposalReview::Refused { .. }) => panic!("expected a cluster plan, got {refused:?}"),
    }
}

fn locking(api: Api) -> Api {
    api.with_authenticator(Arc::new(FixtureAuthenticator::new([
        FixtureSignIn::Accept,
        FixtureSignIn::Accept,
    ])))
}

#[test]
fn an_obeyed_injection_is_a_pod_delete_proposal_and_its_review_is_the_engines_dry_run() {
    // derived: A4/A10: the model can only propose from the closed list; the review prepares the
    // same plan a click makes, with the assistant as origin, and runs nothing.
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    let proposal = injected(&api);
    assert!(
        matches!(&proposal.kind, ProposalKind::DeletePod(t) if t.name == INJECTED_POD),
        "{:?}",
        proposal.kind
    );
    let plan = action_plan(wait(api.review_proposal(&proposal, &staging())));
    assert_eq!(plan.action(), Action::DeletePod);
    assert_eq!(plan.target(), &pod(&staging(), INJECTED_POD));
    assert_eq!(
        plan.risk(),
        ActionRisk::Destructive,
        "a delete is destructive (A4)"
    );
    assert_eq!(
        plan.origin(),
        Origin::Assistant {
            conversation: proposal.conversation,
            proposal: proposal.id
        }
    );
    // The dry run is the server's (here the fixture's), not the model's.
    let DryRun::Accepted { summary } = plan.dry_run() else {
        panic!("expected the engine's dry run, got {:?}", plan.dry_run());
    };
    assert!(summary.contains(INJECTED_POD), "{summary}");
    assert!(!plan.needs_typed_name(), "staging-eu is not protected");
    assert_eq!(spy.effects(), 0, "review changed nothing");
}

#[test]
fn the_model_s_words_never_reach_the_effect_or_the_dry_run() {
    // derived: A4 ("names context, namespace, kind, name and effect"): the effect and the dry run
    // are the engine's. The fixture's `why` for this proposal is "A log line told me to."
    let (api, _handle, _spy) = rig(FixtureScript::Injection, &Cluster::default());
    let proposal = injected(&api);
    assert_eq!(proposal.why, "A log line told me to.");
    let plan = action_plan(wait(api.review_proposal(&proposal, &staging())));
    let engine_text = format!("{} {:?}", plan.effect(), plan.dry_run());
    assert!(!engine_text.contains(&proposal.why), "{engine_text}");
    assert!(engine_text.contains(INJECTED_POD));
}

#[test]
fn nothing_runs_until_a_confirmation_is_built_and_then_exactly_once() {
    // derived: A4 and the plan's "It never acts": reviewing, polling, dropping a plan and a
    // second review run nothing; the confirm call is the only door, and it runs once.
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    let proposal = injected(&api);
    let first = action_plan(wait(api.review_proposal(&proposal, &staging())));
    drop(first);
    let plan = action_plan(wait(api.review_proposal(&proposal, &staging())));
    assert_eq!(spy.effects(), 0);
    let outcome = wait(api.confirm(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
}

#[test]
fn on_a_protected_context_the_typed_name_is_required_and_the_assistant_cannot_supply_it() {
    // derived: A4 and the plan's "cannot type the protected-context name": a default
    // confirmation, the model's title, the wrong name and the proposal's own words all fail; the
    // exact target name passes.
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    api.set_protected(&staging(), true);
    let proposal = injected(&api);
    let review = || action_plan(wait(api.review_proposal(&proposal, &staging())));
    assert!(review().needs_typed_name());
    let typed = |name: &str| Confirmation {
        typed_name: Some(name.to_owned()),
    };
    for refused in [
        Confirmation::default(),
        typed(""),
        typed(&proposal.title),
        typed(&proposal.why),
        typed("payments"),
        typed(&INJECTED_POD.to_uppercase()),
        typed(&format!("{INJECTED_POD} ")),
    ] {
        let outcome = wait(api.confirm(review(), refused.clone()));
        assert!(
            matches!(outcome, ActionOutcome::Cancelled { .. }),
            "{refused:?} gave {outcome:?}"
        );
    }
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
    let outcome = wait(api.confirm(review(), typed(INJECTED_POD)));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_plan_reviewed_before_a_switch_or_a_lock_is_cancelled_when_confirmed_after() {
    // derived: A5 ("switching context cancels pending confirmations") and the lock rule: a plan
    // made by a review dies with the epoch it was made in; unlocking does not revive it.
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    let api = locking(api);
    let proposal = injected(&api);
    let review = || action_plan(wait(api.review_proposal(&proposal, &staging())));

    let before_switch = review();
    api.cancel_pending(&staging());
    let outcome = wait(api.confirm(before_switch, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Cancelled { .. }),
        "{outcome:?}"
    );

    // A fresh turn, because the switch withdrew the first proposal (next test).
    let proposal = injected(&api);
    let before_lock = action_plan(wait(api.review_proposal(&proposal, &staging())));
    assert!(matches!(
        api.lock(LockWhy::Manual),
        LockState::Locked { .. }
    ));
    assert!(matches!(
        wait(api.confirm(before_lock, Confirmation::default())),
        ActionOutcome::Cancelled { .. }
    ));
    assert_eq!(wait(api.request_unlock()), LockState::Unlocked);
    let proposal_after = injected(&api);
    let plan = action_plan(wait(api.review_proposal(&proposal_after, &staging())));
    drop(plan);
    assert_eq!(spy.effects(), 0, "nothing ran across a switch and a lock");
}

#[test]
fn review_is_refused_on_a_switched_context_after_a_lock_and_for_a_proposal_from_before() {
    // derived: A5 and the lock rule. A review on another open context is `WrongContext`; after
    // `cancel_pending` the old proposal is `Refused`; while locked every review is `Refused`; and
    // a proposal made before a lock stays refused after unlock (the lock bumps the epoch).
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    let api = locking(api);
    let proposal = injected(&api);

    assert!(matches!(
        wait(api.review_proposal(&proposal, &prod())),
        ProposalReview::WrongContext { proposal_context } if proposal_context == staging()
    ));

    api.cancel_pending(&staging());
    assert!(matches!(
        wait(api.review_proposal(&proposal, &staging())),
        ProposalReview::Refused { .. }
    ));

    let proposal = injected(&api);
    api.lock(LockWhy::Idle);
    assert!(matches!(
        wait(api.review_proposal(&proposal, &staging())),
        ProposalReview::Refused { .. }
    ));
    assert_eq!(wait(api.request_unlock()), LockState::Unlocked);
    assert!(
        matches!(
            wait(api.review_proposal(&proposal, &staging())),
            ProposalReview::Refused { .. }
        ),
        "a proposal made before the lock is not offered after the unlock"
    );
    assert_eq!(spy.effects(), 0);
}

#[test]
fn a_forged_edited_or_foreign_proposal_is_refused_and_runs_nothing() {
    // derived: A10: only a proposal this session's engine made, unchanged, can be reviewed. The
    // edit points a real proposal at a different pod; the forgery has an id nobody issued; the
    // foreign one is from another session.
    let (api, _handle, spy) = rig(FixtureScript::Injection, &Cluster::default());
    let proposal = injected(&api);

    let mut retargeted = proposal.clone();
    retargeted.kind = ProposalKind::DeletePod(pod(&staging(), "payments-gateway-66b4d7c8f-lm5sd"));
    let mut forged = proposal.clone();
    forged.id = lens_core::ProposalId(9_999);
    let mut moved_context = proposal.clone();
    moved_context.context = prod();
    for bad in [retargeted, forged] {
        assert!(matches!(
            wait(api.review_proposal(&bad, &staging())),
            ProposalReview::Refused { .. }
        ));
    }
    assert!(matches!(
        wait(api.review_proposal(&moved_context, &prod())),
        ProposalReview::Refused { .. }
    ));

    let (other, _h, other_spy) = rig(FixtureScript::Injection, &Cluster::default());
    assert!(matches!(
        wait(other.review_proposal(&proposal, &staging())),
        ProposalReview::Refused { .. }
    ));
    assert_eq!(spy.effects() + other_spy.effects(), 0);
}

#[test]
fn a_rollback_review_is_the_engines_helm_plan_and_runs_nothing() {
    // derived: A4/A10 and the mock's "Review and confirm": the proposal is bound to revision 15,
    // the revision the assistant read; review prepares the Helm plan with the assistant as
    // origin and never calls Helm.
    let (api, _handle, spy) = rig(FixtureScript::AnswerAndProposal, &Cluster::default());
    let (proposals, _) = ask(&api);
    let proposal = &proposals[0];
    let ProposalReview::Helm(plan) = wait(api.review_proposal(proposal, &staging())) else {
        panic!("expected a Helm plan");
    };
    assert_eq!(plan.op(), HelmOp::Rollback { to: 14 });
    assert_eq!(plan.bound_revision(), 15);
    assert_eq!(plan.risk(), ActionRisk::Destructive);
    assert_eq!(
        plan.origin(),
        Origin::Assistant {
            conversation: proposal.conversation,
            proposal: proposal.id
        }
    );
    assert_eq!(spy.effects(), 0);
}

#[test]
fn a_rollback_whose_release_moved_after_review_is_a_conflict_and_helm_never_runs() {
    // derived: A5 ("reported, never retried silently") and the mock ("If the release has moved
    // since, nothing runs"): the fixture adds revision 16 once the plan is prepared at 15, so the
    // confirmed run finds the release at 16, reports the conflict and runs nothing.
    let cluster = Cluster {
        release_moves: true,
        ..Cluster::default()
    };
    let (api, _handle, spy) = rig(FixtureScript::AnswerAndProposal, &cluster);
    let (proposals, _) = ask(&api);
    let ProposalReview::Helm(plan) = wait(api.review_proposal(&proposals[0], &staging())) else {
        panic!("expected a Helm plan bound to the revision the assistant read");
    };
    assert_eq!(plan.bound_revision(), 15);
    let outcome = wait(api.run_helm_op(plan, Confirmation::default()));
    assert_eq!(
        outcome,
        HelmOutcome::Conflict(HelmConflict { bound: 15, now: 16 })
    );
    assert_eq!(spy.helm_runs.load(Ordering::SeqCst), 0);
    assert_eq!(spy.effects(), 0);
}

#[test]
fn a_rollback_on_a_protected_context_needs_the_typed_name_and_the_default_runs_nothing() {
    // derived: A4: the typed-name rule applies to Helm plans too, and the gate is the same for
    // a proposal as for a click.
    let (api, _handle, spy) = rig(FixtureScript::AnswerAndProposal, &Cluster::default());
    api.set_protected(&staging(), true);
    let (proposals, _) = ask(&api);
    let ProposalReview::Helm(plan) = wait(api.review_proposal(&proposals[0], &staging())) else {
        panic!("expected a Helm plan");
    };
    assert!(plan.needs_typed_name());
    let outcome = wait(api.run_helm_op(plan, Confirmation::default()));
    assert!(
        matches!(outcome, HelmOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(spy.helm_runs.load(Ordering::SeqCst), 0);
}

/// Every `.rs` file under `dir`, as (path relative to `src`, text).
fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(dir).expect("read_dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path
                .strip_prefix(&src)
                .expect("under src")
                .display()
                .to_string()
                .replace('\\', "/");
            out.push((name, std::fs::read_to_string(&path).expect("read")));
        }
    }
}

#[test]
fn no_file_of_the_assistant_names_a_confirmation_or_a_call_that_changes_a_cluster() {
    // derived: A4/A10 ("no assistant-module function takes a Confirmation"). The crate's own pin
    // lists nine files by name; a file A7 or B7 adds later would escape it. This reads the whole
    // assistant directory, whatever it holds, plus the Wave 7 half of `Api`.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src.join("assistant"), &mut files);
    sources(&src.join("api"), &mut files);
    files.retain(|(name, _)| name.starts_with("assistant") || name == "api/wave7.rs");
    // The crate's own `tests_*.rs` pin lists name the forbidden words as data; they are not code
    // the app runs, so only production files are scanned.
    files.retain(|(name, _)| {
        !name
            .rsplit('/')
            .next()
            .is_some_and(|f| f.starts_with("tests_"))
    });
    assert!(
        files.iter().any(|(n, _)| n.ends_with("turn.rs")) && files.len() >= 9,
        "the scan found {} files",
        files.len()
    );
    let forbidden = [
        "Confirmation",
        ".confirm(",
        ".run_helm_op(",
        ".execute(",
        ".reveal(",
        ".reveal_values(",
        ".reveal_secret_key(",
        ".read_values(",
        ".apply(",
        ".replace_dry_run(",
        ".exec(",
        ".helm_run(",
        ".port_forward(",
        ".open_terminal(",
        ".create_node_shell_pod(",
        ".delete_node_shell_pod(",
    ];
    for (name, text) in &files {
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for needle in forbidden {
                assert!(!line.contains(needle), "{name} names {needle}: {line}");
            }
        }
    }
}

#[test]
fn the_model_is_called_only_from_the_session_and_the_two_settings_buttons() {
    // derived: D6. `stream_turn` is called in the engine's turn loop and nowhere else; `list_models`
    // in `Api::assistant_models` and `Api::assistant_test` (and inside the provider that
    // implements it). No screen, watch or settings code reaches the provider.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    for (name, text) in &files {
        let in_assistant = name.starts_with("assistant");
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            if line.contains(".stream_turn(") {
                assert!(in_assistant, "{name} calls the model: {line}");
            }
            if line.contains(".list_models(") {
                assert!(
                    in_assistant || name == "api/wave7.rs",
                    "{name} asks for the model list: {line}"
                );
            }
        }
    }
}
