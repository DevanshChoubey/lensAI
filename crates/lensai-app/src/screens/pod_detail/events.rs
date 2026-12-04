//! The Events tab: what the cluster says about this pod. Rows are the watch's, in the order it
//! sent them (the backend sorts, rule A7); the screen does not reorder or count them. Columns:
//! type (pill), reason, message, count, last seen as an age.

use super::{DetailView, tone_pill};
use crate::screens::pill::PillTone;
use crate::screens::states::{self, Body, Tone};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::{FreshnessOpts, freshness_line};
use crate::theme;
use egui::{RichText, Ui};
use lensai_api::Watch;
use lensai_core::{EventRow, EventType, ObjectRef, QueryResult, age_since};
use std::time::SystemTime;

const TYPE: usize = 0;
const REASON: usize = 1;
const MESSAGE: usize = 2;
const COUNT: usize = 3;
const LAST_SEEN: usize = 4;

const fn column(title: &'static str, width: Option<f32>, right: bool) -> Column {
    Column {
        title,
        width,
        min_width: 200.0,
        right,
        enabled: true,
        optional: false,
    }
}

const COLUMNS: [Column; 5] = [
    column("Type", Some(110.0), false),
    column("Reason", Some(170.0), false),
    column("Message", None, false),
    column("Count", Some(70.0), true),
    column("Last seen", Some(90.0), true),
];

/// The tone of an event type's pill: exhaustive over [`EventType`] (rule A3). A type the app has
/// no word for is neutral.
fn type_tone(event_type: &EventType) -> PillTone {
    match event_type {
        EventType::Normal => PillTone::Ok,
        EventType::Warning => PillTone::Bad,
        EventType::Other(_) => PillTone::Idle,
    }
}

/// The word on the pill, as the server wrote it.
fn type_word(event_type: &EventType) -> &str {
    match event_type {
        EventType::Normal => "Normal",
        EventType::Warning => "Warning",
        EventType::Other(other) => other,
    }
}

/// Draws the tab: the freshness line, then the table or the state the watch is in.
pub(super) fn show(
    ui: &mut Ui,
    view: &DetailView<'_>,
    context: &str,
    watch: &Watch<EventRow>,
    target: &ObjectRef,
    since: SystemTime,
) {
    let latest = watch.latest();
    let result = latest.as_deref();
    let what = match result {
        Some(QueryResult::Value(snapshot)) => match snapshot.value.len() {
            1 => "1 event".to_owned(),
            n => format!("{n} events"),
        },
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => "events".to_owned(),
    };
    freshness_line(
        ui,
        &view.theme.palette,
        result,
        &FreshnessOpts {
            now: view.now,
            zone: view.zone,
            what: &what,
            rows: "",
            connecting_since: Some(since),
            reduce_motion: view.reduce_motion,
            partial_note: false,
            reading_again: None,
        },
    );
    ui.add_space(8.0);
    let theme = &view.theme;
    let scope = target.namespace.as_deref().unwrap_or("this cluster");
    match states::classify(result) {
        Body::Connecting => states::connecting(ui, theme, "events", context),
        Body::Forbidden(error) => states::forbidden(ui, theme, "events", context, scope, error),
        Body::Failed(error) => states::failed(ui, theme, "events", context, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "events", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "events", missing);
            }
            if rows.is_empty() {
                none(ui, view, &target.name, live, missing.is_some());
            } else {
                list(ui, view, rows);
            }
        }
    }
}

/// No events: a value, and it says what it rests on.
fn none(ui: &mut Ui, view: &DetailView<'_>, pod: &str, live: bool, partial: bool) {
    let basis = if partial {
        "Some events could not be read, so this is not the same as none."
    } else if live {
        "The watch is connected and found none. Kubernetes keeps events for about an hour."
    } else {
        "The last state seen had none."
    };
    states::card(
        ui,
        &view.theme,
        Tone::Quiet,
        theme::icons::BELL,
        &format!("No events about {pod}"),
        &[basis.to_owned()],
    );
}

fn list(ui: &mut Ui, view: &DetailView<'_>, rows: &[EventRow]) {
    let spec = TableSpec {
        id: "pod-detail-events",
        columns: &COLUMNS,
        // Events are shown as received: no column is the sort.
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: rows.len(),
    };
    table::show(ui, &view.theme, &spec, &|_| false, &mut |ui, row, col| {
        if let Some(event) = rows.get(row) {
            cell(ui, view, event, col);
        }
    });
}

fn cell(ui: &mut Ui, view: &DetailView<'_>, event: &EventRow, col: usize) {
    let p = view.theme.palette;
    match col {
        TYPE => tone_pill(
            ui,
            &view.theme,
            type_tone(&event.event_type),
            type_word(&event.event_type),
        ),
        REASON => text_cell(ui, RichText::new(&event.reason).color(p.ink)),
        MESSAGE => {
            // One line, cut at the cell edge; the whole message is in the tooltip.
            text_cell_response(ui, RichText::new(&event.message).color(p.ink_2))
                .on_hover_text(&event.message);
        }
        COUNT => text_cell(
            ui,
            RichText::new(format!("\u{d7}{}", event.count)).color(p.ink_3),
        ),
        LAST_SEEN => text_cell(
            ui,
            RichText::new(
                event
                    .last_seen
                    .map_or_else(|| "unknown".to_owned(), |at| age_since(at, view.now)),
            )
            .color(p.ink_3),
        ),
        _ => {}
    }
}
