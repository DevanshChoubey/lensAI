//! The words of a list read from several namespaces that differ. Every expected string is the
//! approved mock's (design/mock/index.html, block "Wave 23", `header` and `MNS_WORD`; NOTES "Wave
//! 23" Z3 to Z6) with its names and counts, unless a test says otherwise.

use super::freshness::{FreshnessOpts, LineKind, freshness_text};
use super::parts::{Action, Odd, all_refused, note, pill};
use super::time::ClockZone;
use kubecortex_core::{
    ContextId, Freshness, NamespacePart, NamespaceScope, PartState, QueryError, QueryErrorKind,
    QueryResult, ResultScope, Snapshot, Target,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 14:05 UTC on 1970-01-01: 14 x 60 + 5 minutes after the epoch.
fn at_14_05() -> SystemTime {
    UNIX_EPOCH + Duration::from_mins(14 * 60 + 5)
}

fn opts(what: &'static str) -> FreshnessOpts<'static> {
    FreshnessOpts {
        now: at_14_05() + Duration::from_mins(4),
        zone: ClockZone::Utc,
        what,
        rows: "pods",
        connecting_since: None,
        reduce_motion: true,
        partial_note: false,
        reading_again: None,
    }
}

fn live() -> PartState {
    PartState::Answered {
        freshness: Freshness::Live,
        missing: Vec::new(),
    }
}

fn stale() -> PartState {
    PartState::Answered {
        freshness: Freshness::Stale { since: at_14_05() },
        missing: Vec::new(),
    }
}

fn refused() -> PartState {
    PartState::Failed {
        kind: QueryErrorKind::Forbidden,
        message: "pods is forbidden".to_owned(),
    }
}

/// `checkout`, `payments` and `ledger-sync`, as the mock has them.
fn scope(states: [PartState; 3]) -> ResultScope {
    let parts = ["checkout", "payments", "ledger-sync"]
        .into_iter()
        .zip(states)
        .map(|(namespace, state)| NamespacePart {
            namespace: namespace.to_owned(),
            state,
        })
        .collect();
    ResultScope::Namespaces { parts }
}

fn words(scope: &ResultScope, what: &'static str) -> String {
    let pill = pill(scope, &opts(what)).expect("the namespaces differ");
    format!("{} {}", pill.lead, pill.tail)
}

/// The note as one text, with the bold parts in `<b>`.
fn said(scope: &ResultScope, what: &'static str) -> (String, Vec<Action>) {
    let note = note(scope, &opts(what)).expect("the namespaces differ");
    let text = note.text.iter().map(|(words, bold)| {
        if *bold {
            format!("<b>{words}</b>")
        } else {
            words.clone()
        }
    });
    (text.collect(), note.actions)
}

#[test]
fn a_refused_namespace_is_named_and_the_count_is_a_lower_bound() {
    let scope = scope([live(), refused(), live()]);
    assert_eq!(words(&scope, "7 pods"), "Partial \u{b7} 7+ pods");
    let (text, actions) = said(&scope, "7 pods");
    assert_eq!(
        text,
        "Your account cannot list pods in <b>payments</b>. The 7 pods below are from checkout and \
         ledger-sync; there may be more."
    );
    assert_eq!(actions, [Action::Remove(vec!["payments".to_owned()])]);
}

#[test]
fn a_stale_namespace_keeps_its_count_and_names_the_time() {
    let scope = scope([live(), stale(), live()]);
    assert_eq!(words(&scope, "12 pods"), "Part stale \u{b7} 12 pods");
    let (text, actions) = said(&scope, "12 pods");
    assert_eq!(
        text,
        "<b>payments</b> stopped updating at 14:05. Its rows are marked; checkout and ledger-sync \
         are live."
    );
    assert_eq!(actions, [Action::Reconnect]);
}

#[test]
fn a_namespace_with_no_answer_yet_makes_the_count_so_far() {
    let scope = scope([live(), PartState::Connecting, live()]);
    assert_eq!(words(&scope, "7 pods"), "Connecting \u{b7} 7+ pods so far");
    let (text, actions) = said(&scope, "7 pods");
    assert_eq!(
        text,
        "<b>payments</b> has not answered yet. The 7 pods below are from checkout and ledger-sync."
    );
    assert_eq!(actions, []);
}

// derived from rule A1: the mock draws one difference at a time. Refused outranks connecting and
// stale in the pill, the count stays a lower bound, and the note says each of them.
#[test]
fn several_differences_at_once_are_all_named() {
    let scope = scope([refused(), PartState::Connecting, stale()]);
    assert_eq!(words(&scope, "1 pod"), "Partial \u{b7} 1+ pod");
    let (text, actions) = said(&scope, "1 pod");
    assert_eq!(
        text,
        "Your account cannot list pods in <b>checkout</b>. <b>payments</b> has not answered yet. \
         The 1 pod below is from ledger-sync; there may be more. <b>ledger-sync</b> stopped \
         updating at 14:05. Its rows are marked."
    );
    assert_eq!(
        actions,
        [
            Action::Remove(vec!["checkout".to_owned()]),
            Action::Reconnect
        ]
    );
}

// derived from rule A1: with no row read and part unknown there is no number to give, so none is
// given; "0+" or "0 pods" would read as none.
#[test]
fn no_row_and_a_refused_namespace_gives_no_count() {
    let scope = scope([live(), refused(), live()]);
    assert_eq!(words(&scope, "0 pods"), "Partial ");
    let (text, _) = said(&scope, "0 pods");
    assert!(!text.contains('0'), "{text}");
}

// derived from rule A2: a one-shot read keeps its time; a watch whose namespaces differ is never
// "Live".
#[test]
fn the_line_says_part_for_a_watch_and_keeps_a_snapshot_a_snapshot() {
    let value = |freshness| {
        QueryResult::Value(Snapshot {
            value: vec![0u8; 7],
            freshness,
            scope: scope([live(), refused(), live()]),
        })
    };
    let text = freshness_text(Some(&value(Freshness::Live)), &opts("7 pods"));
    assert_eq!(text.kind, LineKind::Part);
    assert_eq!(text.full(), "Partial \u{b7} 7+ pods");
    let read = value(Freshness::Snapshot { at: at_14_05() });
    let text = freshness_text(Some(&read), &opts("7 pods"));
    assert_eq!(text.kind, LineKind::Snapshot);
}

// The mock's `MNS_WORD`. A refused or connecting namespace has no pod count (Z3).
#[test]
fn the_list_says_why_a_namespace_differs_and_counts_only_rows_that_were_read() {
    let stale = Odd::Stale("14:05".to_owned());
    assert_eq!(Odd::NoAccess.words(), "no access");
    assert_eq!(Odd::Connecting.words(), "connecting");
    assert_eq!(stale.words(), "stale since 14:05");
    assert!(stale.has_count());
    assert!(!Odd::NoAccess.has_count());
    assert!(!Odd::Connecting.has_count());
}

// derived from Z6 and rule A1: only a refusal of every one of several namespaces is "No access"; a
// dropped connection is not, and one namespace keeps the words it had.
#[test]
fn no_access_is_every_one_of_several_refused() {
    let error = |kind| QueryError {
        kind,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: None,
            kind: "Pod".to_owned(),
            name: None,
        },
        message: String::new(),
    };
    let one = NamespaceScope::One("checkout".to_owned());
    let two = one.with("payments").expect("two fit");
    assert!(all_refused(&error(QueryErrorKind::Forbidden), &two));
    assert!(!all_refused(&error(QueryErrorKind::ConnectionFailed), &two));
    assert!(!all_refused(&error(QueryErrorKind::Forbidden), &one));
}
