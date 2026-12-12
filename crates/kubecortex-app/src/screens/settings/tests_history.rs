//! Settings > Context > Saved history (Wave 40): retention, size, the store's state and Clear
//! history with its confirmation.
//!
//! provenance: derived from the mock (`#screen=settings&setPane=context`, `#w40form=clear-history`
//! in `design/mock/NOTES.md`, "Timeline"): 7 days and 50 MiB are the spec's numbers; the sizes are
//! written here by hand: 3 670 016 bytes is 3.5 MiB (3.5 x 1 048 576), and 52 428 800 is 50 MiB.

use super::tests::{H, data, open, shown};
use super::{Action, ContextHistory, ContextMetrics, Pane};
use egui_kittest::kittest::Queryable;
use kubecortex_api::history_store::{HistoryInfo, StoreStatus};
use kubecortex_core::{ContextId, MetricsSource, MetricsSourceView};
use std::path::PathBuf;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn info(status: StoreStatus) -> HistoryInfo {
    HistoryInfo {
        status,
        used_bytes: 3_670_016,
        cap_bytes: 52_428_800,
        retention_days: 7,
        since: None,
        path: Some(PathBuf::from(
            "/home/demo/.local/share/kubecortex/history/staging-eu.jsonl",
        )),
        changes: 412,
    }
}

fn pane(history: Option<HistoryInfo>) -> H {
    let mut data = data();
    data.metrics = vec![ContextMetrics {
        id: staging(),
        name: "staging-eu".to_owned(),
        view: MetricsSourceView::unchecked(MetricsSource::Auto),
    }];
    data.history = vec![ContextHistory {
        id: staging(),
        info: history,
    }];
    open(Pane::Context, data)
}

#[test]
fn a_readable_store_says_how_long_how_much_and_where() {
    let h = pane(Some(info(StoreStatus::Readable)));
    assert!(shown(&h, "Saved history"));
    assert!(shown(
        &h,
        "Kept for 7 days or 50.0 MiB, the oldest dropped first."
    ));
    assert!(shown(&h, "412 changes saved, 3.5 MiB of 50.0 MiB used."));
    assert!(shown(&h, "staging-eu.jsonl"));
}

#[test]
fn an_unreadable_store_says_nothing_was_deleted() {
    let h = pane(Some(info(StoreStatus::Unreadable {
        reason: "line 3 is not JSON".to_owned(),
    })));
    assert!(shown(
        &h,
        "The file could not be read (line 3 is not JSON). Nothing was changed or deleted."
    ));
}

#[test]
fn an_older_schema_says_nothing_was_deleted() {
    let h = pane(Some(info(StoreStatus::OtherSchema { found: 0 })));
    assert!(shown(
        &h,
        "schema 0, which this version does not read. Nothing was changed or deleted."
    ));
}

#[test]
fn a_store_not_read_yet_says_so() {
    let h = pane(None);
    assert!(shown(&h, "Not read yet."));
}

#[test]
fn clear_history_asks_first_and_only_the_confirmation_acts() {
    let mut h = pane(Some(info(StoreStatus::Readable)));
    h.get_by_label("Clear history").click();
    h.run_steps(4);
    assert!(shown(&h, "Clear the saved history for staging-eu?"));
    assert_eq!(
        h.state().actions.len(),
        0,
        "opening the dialog changes nothing"
    );
    // Cancel closes it and acts on nothing.
    h.get_by_label("Cancel").click();
    h.run_steps(4);
    assert!(!shown(&h, "Clear the saved history for staging-eu?"));
    assert_eq!(h.state().actions.len(), 0);
    h.get_by_label("Clear history").click();
    h.run_steps(4);
    // The dialog's own button is the second one named Clear history.
    h.get_all_by_label("Clear history").last().unwrap().click();
    h.run_steps(4);
    let acted: Vec<&Action> = h.state().actions.iter().collect();
    assert!(matches!(acted.as_slice(), [Action::ClearHistory(id)] if *id == staging()));
}
