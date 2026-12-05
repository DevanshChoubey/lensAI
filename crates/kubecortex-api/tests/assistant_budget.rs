//! H7, the turn's budgets and a moved release, through the real reads
//! (`docs/plans/wave-7.md`, "H7 pending A7", items 7 and 12).
//!
//! Provenance: derived from plan item 7 (12 tool calls, 16 KiB per read, 24 rounds, no retry)
//! and item 12 (a release already at revision 16 when the proposal read at 15 is reviewed);
//! read 2026-11-29. Counts are written here from the plan, not from the engine.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "clippy.toml lets tests unwrap, expect, panic and index; this binary's helpers sit outside #[test] functions, which that setting does not reach"
)]

mod assistant_common;

use assistant_common::{
    Cluster, ask, call_named, call_read, calls_then, finish, real_cluster, real_rig, staging, wait,
};
use kubecortex_api::{PROPOSE_TOOL, ProposalReview, ReadTool, TurnPoll};
use kubecortex_core::AssistantError;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn secret_read(id: usize) -> kubecortex_llm::StreamItem {
    call_read(
        &format!("c{id}"),
        ReadTool::SecretKeys,
        Some("payments"),
        Some("payments-gateway-db"),
    )
}

#[test]
fn a_model_that_makes_13_reads_in_a_turn_gets_a_refusal_for_the_13th_and_the_backend_sees_12() {
    // derived: plan item 7 ("13 read calls in one turn gets 'tool budget used' for the 13th and
    // the backend sees exactly 12 reads"). The engine's wording is "Too many reads in one
    // question. Answer with what you have."; the plan's quoted words are not asserted, only that the
    // 13th is an error that carries no read. `SecretKeys` makes exactly one backend call.
    let play = calls_then((1..=13).map(secret_read).collect(), "done");
    let (api, provider, spy) = real_rig(&real_cluster(false), play);
    let mut ticket = ask(&api, "check the secret");
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    let results = provider.tool_results();
    assert_eq!(results.len(), 13);
    assert!(
        results[..12]
            .iter()
            .all(|r| !r.is_error && r.content.contains("<read id="))
    );
    assert!(results[12].is_error, "{:?}", results[12]);
    assert!(!results[12].content.contains("<read"), "{:?}", results[12]);
    assert!(
        results[12]
            .content
            .to_ascii_lowercase()
            .contains("too many"),
        "it says why: {:?}",
        results[12]
    );
    assert_eq!(spy.count("get_secret"), 12);
    assert_eq!(spy.seen().len(), 12, "no other read was made");
}

#[test]
fn a_read_that_returns_5000_lines_adds_at_most_16_kib_to_the_request() {
    // derived: plan item 7 ("a read that returns 5000 lines adds at most 16 KiB to the request")
    // and the cap's stated purpose. 5000 pods come through a watch list (`log_tail` asks for only
    // 200). The result is cut by lines with a count left, and the first lines are kept.
    let cluster = Cluster {
        bulk_pods: 5000,
        ..real_cluster(false)
    };
    let play = calls_then(
        vec![call_read("c", ReadTool::Pods, Some("payments"), None)],
        "done",
    );
    let (api, provider, _spy) = real_rig(&cluster, play);
    let mut ticket = ask(&api, "list");
    assert!(matches!(finish(&mut ticket), TurnPoll::Done(..)));
    let result = provider
        .tool_results()
        .into_iter()
        .next()
        .expect("a result");
    assert!(!result.is_error);
    assert!(
        result.content.len() <= 16 * 1024,
        "{} bytes",
        result.content.len()
    );
    assert!(
        result.content.contains("more lines not shown"),
        "the cut is said"
    );
    assert!(result.content.contains("bulk-pod-0001"), "the head is kept");
    assert!(
        !result.content.contains("bulk-pod-5000"),
        "the tail is the part left out"
    );
}

#[test]
fn a_model_that_never_stops_asking_for_reads_ends_with_round_limit_after_24_calls_and_is_not_retried()
 {
    // derived: plan item 7 ("a model that never stops asking for reads ends with `RoundLimit`
    // after 24 rounds (24 provider calls) and the turn is not retried"). Only 12 of the 24 rounds'
    // reads reach the backend.
    let play: assistant_common::Play =
        Box::new(|_, _| vec![secret_read(1), assistant_common::TOOL_USE]);
    let (api, provider, spy) = real_rig(&real_cluster(false), play);
    let mut ticket = ask(&api, "again");
    assert_eq!(
        finish(&mut ticket),
        TurnPoll::Failed(AssistantError::RoundLimit)
    );
    assert_eq!(provider.calls(), 24);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(provider.calls(), 24, "the turn is not retried");
    assert_eq!(
        spy.count("get_secret"),
        12,
        "the call budget held across rounds"
    );
}

#[test]
fn a_release_that_moved_to_revision_16_after_the_assistant_read_15_is_moved_and_nothing_runs() {
    // derived: plan item 12. The assistant reads `payments-gateway` (the mock's release is at
    // revision 15) and proposes a rollback to 14; then the release is at 16. `review_proposal`
    // returns `Moved`, nothing was prepared as a plan, and `helm_run` is never called.
    let play = calls_then(
        vec![
            call_read(
                "c",
                ReadTool::HelmReleases,
                Some("payments"),
                Some("payments-gateway"),
            ),
            call_named(
                "p",
                PROPOSE_TOOL,
                json!({"kind": "helm_rollback", "namespace": "payments", "name": "payments-gateway",
                       "to": 14, "title": "Roll back", "why": "7.0.0 broke the gateway"}),
            ),
        ],
        "done",
    );
    let (api, _provider, spy) = real_rig(&real_cluster(false), play);
    let mut ticket = ask(&api, "roll it back?");
    let TurnPoll::Done(_, proposals) = finish(&mut ticket) else {
        panic!("expected an answer");
    };
    assert_eq!(proposals.len(), 1);
    // Control: while the release is still at 15 the review is a plan.
    let before = wait(api.review_proposal(&proposals[0], &staging()));
    assert!(matches!(before, ProposalReview::Helm(_)), "{before:?}");
    spy.move_releases_to(16);
    let after = wait(api.review_proposal(&proposals[0], &staging()));
    let ProposalReview::Moved { reason } = after else {
        panic!("expected Moved, got {after:?}");
    };
    assert!(reason.contains("16") && reason.contains("15"), "{reason}");
    assert_eq!(spy.helm_runs.load(Ordering::SeqCst), 0);
    assert_eq!(spy.effects(), 0);
}
