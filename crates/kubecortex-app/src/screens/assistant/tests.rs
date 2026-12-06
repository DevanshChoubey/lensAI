//! The panel over the hand-built conversations of `preview`.
//!
//! provenance: every expected string is the mock's (`asstThread`, `asstWho`, `asstProposal` in
//! `design/mock/index.html`, read 2026-11-29), named in the test as "observed: design/mock/index.html
//! <state>". Counts and times in the bylines are worked by hand from the mock's data (14:07:40 as
//! the oldest read of four, 3174 bytes is 3.1 KB).

use super::preview::{PreviewState, preview};
use super::words::{fresh, kilobytes};
use crate::shell::ClockZone;
use crate::test_support::ready;
use crate::theme::Theme;
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_core::Freshness;
use std::time::{Duration, UNIX_EPOCH};

fn harness(state: PreviewState) -> Harness<'static, PreviewState> {
    let mut h = Harness::builder()
        .with_size(vec2(390.0, 1288.0))
        .build_ui_state(
            |ui, state: &mut PreviewState| {
                if ready(ui.ctx()) {
                    preview(ui, &Theme::light(), *state);
                }
            },
            state,
        );
    h.run_steps(4);
    h
}

fn shown(h: &Harness<'_, PreviewState>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn answer_and_proposal_state() {
    // observed: design/mock/index.html answer and proposal. 4 cited sources, oldest read 14:07:40,
    // 3174 bytes rounds to 3.1 KB.
    let h = harness(PreviewState::Answer);
    assert!(shown(
        &h,
        "Assistant, from 4 sources. Oldest: snapshot 14:07:40. Sent 3.1 KB to api.example.com."
    ));
    assert!(shown(&h, "Roll back payments-gateway to revision 14"));
    assert!(shown(&h, "Review and confirm"));
    assert!(shown(&h, "Open Helm diff"));
    assert!(shown(&h, "Dismiss"));
    assert!(shown(&h, "Not established:"));
}

#[test]
fn the_proposal_card_says_whose_words_the_reason_is() {
    // observed: design/mock/index.html answer and proposal ("The model's words").
    let h = harness(PreviewState::Answer);
    assert!(shown(&h, "The model's words: "));
}

#[test]
fn a_proposal_on_another_context_offers_to_switch_not_to_review() {
    // observed: design/mock/index.html answer and proposal with the context switched.
    let h = harness(PreviewState::OtherContext);
    assert!(shown(&h, "Switch to staging-eu to review"));
    assert!(!shown(&h, "Review and confirm"));
}

#[test]
fn a_dismissed_proposal_says_nothing_ran() {
    // observed: design/mock/index.html answer and proposal, after Dismiss.
    let h = harness(PreviewState::Dismissed);
    assert!(shown(&h, "Proposal dismissed. Nothing ran."));
    assert!(!shown(&h, "Review and confirm"));
}

#[test]
fn a_moved_release_says_not_opened() {
    // observed: design/mock/index.html proposal, release moved (the title; the reason is the
    // engine's).
    let h = harness(PreviewState::Moved);
    assert!(shown(&h, "Not opened"));
}

#[test]
fn empty_and_setup_states() {
    // observed: design/mock/index.html nothing asked yet, and no model set up.
    let h = harness(PreviewState::Empty);
    assert!(shown(&h, "Nothing yet. Ask about staging-eu below"));
    let h = harness(PreviewState::Setup);
    assert!(shown(&h, "No model is set up"));
    assert!(shown(&h, "Set up a model"));
    assert!(shown(&h, "Nothing is sent until a model is set up."));
}

#[test]
fn error_states_use_the_mocks_titles() {
    // observed: design/mock/index.html key rejected, provider unreachable, rate limited, provider
    // failed (500), needed too many rounds, conversation on another context.
    for (state, title) in [
        (PreviewState::KeyRejected, "The provider rejected the key"),
        (PreviewState::Unreachable, "Could not reach api.example.com"),
        (
            PreviewState::RateLimited,
            "The provider is rate limiting this key",
        ),
        (PreviewState::Failed, "The provider failed"),
        (PreviewState::Rounds, "Too many rounds"),
        (PreviewState::WrongContext, "Not on this context"),
    ] {
        assert!(shown(&harness(state), title), "{state:?}");
    }
}

#[test]
fn the_rate_limit_and_failure_texts_carry_the_engines_numbers() {
    // observed: design/mock/index.html rate limited ("asked for a wait of 40 s") and provider
    // failed (500, the quoted message).
    assert!(shown(
        &harness(PreviewState::RateLimited),
        "asked for a wait of 40 s"
    ));
    let h = harness(PreviewState::Failed);
    assert!(shown(&h, "answered 500"));
    assert!(shown(&h, "upstream connect error"));
}

#[test]
fn stopped_and_cut_off_and_stale_and_secret_and_unsourced() {
    // observed: design/mock/index.html stopped, reply cut off, stale data cited, asked for a
    // secret, a claim with no source.
    let h = harness(PreviewState::Stopped);
    assert!(shown(&h, "Nothing was answered. Ask again to start over."));
    let h = harness(PreviewState::CutOff);
    assert!(shown(&h, "Ask it to continue"));
    let h = harness(PreviewState::Stale);
    assert!(shown(&h, "Part of this answer is stale"));
    assert!(shown(&h, "stale since 14:02:10"));
    let h = harness(PreviewState::Secret);
    assert!(shown(&h, "Open the Secret"));
    let h = harness(PreviewState::Unsourced);
    assert!(shown(&h, "No source"));
}

#[test]
fn the_conversations_list_holds_the_selected_one_and_the_older_one() {
    // observed: design/mock/index.html (the drawer's conversation list: the question being asked
    // and "Node ip-10-4-1-90 not ready"), whose rows are painted, not labels, so the state is read.
    let state = super::preview::built(PreviewState::Answer);
    let titles: Vec<&str> = state
        .conversations
        .iter()
        .map(|c| c.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "Why is payments-gateway failing?",
            "Node ip-10-4-1-90 not ready"
        ]
    );
    assert_eq!(state.selected, Some(0));
}

#[test]
fn freshness_and_size_words() {
    // derived: the mock's frTxt and kb: live, "snapshot HH:MM:SS", "stale since HH:MM:SS"; 1229
    // bytes is 1.2 KB, 1024 is 1.0 KB (tenths, half up).
    let t =
        UNIX_EPOCH + Duration::from_hours(499_992) + Duration::from_secs(14 * 3600 + 7 * 60 + 40);
    assert_eq!(fresh(Freshness::Live, ClockZone::Utc), "live");
    assert_eq!(
        fresh(Freshness::Snapshot { at: t }, ClockZone::Utc),
        "snapshot 14:07:40"
    );
    assert_eq!(
        fresh(Freshness::Stale { since: t }, ClockZone::Utc),
        "stale since 14:07:40"
    );
    assert_eq!(kilobytes(1229), "1.2");
    assert_eq!(kilobytes(1024), "1.0");
    assert_eq!(kilobytes(3174), "3.1");
}

#[test]
fn conversations_are_in_a_header_menu_not_a_list_under_the_header() {
    // derived: NOTES U6: conversations move into a header menu; the button says how many there
    // are. The Answer preview holds two conversations.
    let h = harness(PreviewState::Answer);
    h.get_by_label("Conversations, 2");
    assert!(
        !shown(&h, "Kept in memory until you quit."),
        "the list is not drawn until the menu is open"
    );
    let mut h = harness(PreviewState::Answer);
    h.get_by_label("Conversations, 2").click();
    h.run_steps(4);
    assert!(shown(&h, "Kept in memory until you quit."));
}

#[test]
fn with_no_conversation_there_is_no_menu_button() {
    // derived: NOTES U6 and the mock: the button is drawn only when there is a conversation.
    let h = harness(PreviewState::Empty);
    assert!(!shown(&h, "Conversations,"));
}

#[test]
fn the_contract_is_one_line_once_the_session_has_asked_more_than_one_question() {
    // derived: NOTES U6: "Reads only · proposes, you confirm · sends to api.example.com", the whole
    // text behind an info button.
    let h = harness(PreviewState::Answer);
    assert!(shown(
        &h,
        "Reads only · proposes, you confirm · sends to api.example.com"
    ));
    h.get_by_label("What the assistant may do");
    assert!(!shown(
        &h,
        "Nothing goes to the model until you press Send or Ask why"
    ));
}

#[test]
fn the_full_contract_shows_when_empty_unset_and_on_the_first_question() {
    // derived: NOTES U6: the full contract still shows in the empty and no-key states and on the
    // first question of a session (one conversation with one question).
    for state in [PreviewState::Empty, PreviewState::Setup, PreviewState::Node] {
        let h = harness(state);
        assert!(
            shown(
                &h,
                "Nothing goes to the model until you press Send or Ask why"
            ),
            "{state:?}"
        );
        assert!(!shown(&h, "What the assistant may do"), "{state:?}");
    }
}

#[test]
fn first_question_is_read_from_the_conversations() {
    // derived: no conversation, or one conversation with one question, owes the full contract;
    // two conversations do not.
    assert!(super::preview::built(PreviewState::Empty).first_question());
    assert!(super::preview::built(PreviewState::Node).first_question());
    assert!(!super::preview::built(PreviewState::Answer).first_question());
}

#[test]
fn the_contract_line_names_the_host_or_omits_the_clause() {
    // derived: the line has the host when a model is set up; without one nothing is sent anywhere,
    // so the clause is left out.
    assert_eq!(
        super::frame::contract_line("api.example.com"),
        "Reads only · proposes, you confirm · sends to api.example.com"
    );
    assert_eq!(
        super::frame::contract_line(""),
        "Reads only · proposes, you confirm"
    );
}
