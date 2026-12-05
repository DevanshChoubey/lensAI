//! Wave 18: the bookkeeping of the rows an operator list keeps for a refresh (`answer` and the
//! per-kind Flux stashes). provenance: derived from owner decision 8 (`docs/plans/wave-18.md`: a
//! refresh keeps the rows and says when they were read; a new answer replaces them for good) and
//! rule A1 (a failure is not rows, so nothing is kept for it). Rows are plain numbers; the
//! times are the fixture epoch plus whole seconds.

use super::{Held, Wave11, answer};
use crate::app::rereading::Stash;
use kubecortex_api::fixture_epoch;
use kubecortex_core::{
    Freshness, QueryError, QueryErrorKind, QueryResult, ResultScope, Snapshot, Target,
};
use std::sync::Arc;
use std::time::Duration;

fn at(secs: u64) -> std::time::SystemTime {
    fixture_epoch() + Duration::from_secs(secs)
}

fn rows(values: &[u8], freshness: Freshness) -> Arc<QueryResult<Vec<u8>>> {
    Arc::new(QueryResult::Value(Snapshot {
        value: values.to_vec(),
        freshness,
        scope: ResultScope::Complete,
    }))
}

fn failed() -> Arc<QueryResult<Vec<u8>>> {
    Arc::new(QueryResult::Error(QueryError {
        kind: QueryErrorKind::ConnectionFailed,
        target: Target {
            context: kubecortex_core::ContextId("lab".to_owned()),
            namespace: None,
            kind: "Application".to_owned(),
            name: None,
        },
        message: "timeout".to_owned(),
    }))
}

fn value_of(held: &Held<u8>) -> Vec<u8> {
    match &*held.0 {
        QueryResult::Value(snapshot) => snapshot.value.clone(),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => Vec::new(),
    }
}

#[test]
fn nothing_kept_and_nothing_answered_is_no_answer() {
    let mut stash = Stash::<u8>::default();
    assert!(answer(None, &mut stash).is_none());
}

#[test]
fn a_refresh_shows_the_kept_rows_with_when_they_were_read() {
    let mut stash = Stash::<u8>::default();
    stash.hold(Some(rows(&[1, 2], Freshness::Live)), at(30));
    let shown = answer(None, &mut stash).expect("the kept rows");
    assert_eq!(value_of(&shown), vec![1, 2]);
    assert_eq!(shown.1, Some(at(30)));
}

#[test]
fn a_second_refresh_before_the_first_answered_keeps_the_same_rows_and_time() {
    let mut stash = Stash::<u8>::default();
    stash.hold(Some(rows(&[1], Freshness::Live)), at(30));
    // The watch was reopened and has not answered: a second refresh holds nothing new.
    stash.hold(None, at(60));
    let shown = answer(None, &mut stash).expect("the rows are still kept");
    assert_eq!(value_of(&shown), vec![1]);
    assert_eq!(shown.1, Some(at(30)), "still the time they were read");
}

#[test]
fn a_new_answer_replaces_the_kept_rows_for_good() {
    let mut stash = Stash::<u8>::default();
    stash.hold(Some(rows(&[1], Freshness::Live)), at(30));
    let shown = answer(Some(rows(&[9], Freshness::Live)), &mut stash).expect("the new answer");
    assert_eq!(value_of(&shown), vec![9]);
    assert_eq!(shown.1, None, "a live answer is not marked");
    assert!(
        answer(None, &mut stash).is_none(),
        "the old rows are gone once an answer arrived"
    );
}

#[test]
fn a_failure_is_not_kept_so_the_next_refresh_reads_as_a_first_read() {
    let mut stash = Stash::<u8>::default();
    stash.hold(Some(failed()), at(30));
    assert!(answer(None, &mut stash).is_none());
}

#[test]
fn rows_of_a_dropped_watch_are_marked_with_when_the_watch_dropped() {
    let mut stash = Stash::<u8>::default();
    stash.hold(Some(rows(&[3], Freshness::Stale { since: at(10) })), at(40));
    let shown = answer(None, &mut stash).expect("the kept rows");
    assert_eq!(
        shown.1,
        Some(at(10)),
        "stale rows were read when it dropped"
    );
}

#[test]
fn a_refresh_with_no_list_open_keeps_and_shows_nothing() {
    // F5 on a screen whose watches were never opened must not invent rows to mark.
    let mut state = Wave11::default();
    state.refresh(at(30));
    let latest = state.read_latest();
    assert!(latest.argo.is_none());
    assert_eq!(latest.flux.len(), 0);
    assert!(latest.rollouts.is_none());
    assert!(state.kept.argo.at().is_none());
    assert!(state.kept.rollouts.at().is_none());
    assert_eq!(state.kept.flux.len(), 0);
}
