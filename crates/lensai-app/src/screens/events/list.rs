//! The events table: last seen, type, reason, object, message, count. Rows are shown in the order
//! [`visible`] gives (rule A7), and nothing here counts anything (rule C5).

use super::link::{self, Target};
use crate::screens::ns_cell::as_of;
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use lensai_core::{EventRow, EventType, age_since, sanitize_log_text};
use std::cmp::{Ordering, Reverse};

const LAST_SEEN: usize = 0;
const TYPE: usize = 1;
const REASON: usize = 2;
const OBJECT: usize = 3;
const MESSAGE: usize = 4;
const COUNT: usize = 5;

const fn column(title: &'static str, width: Option<f32>, min_width: f32, right: bool) -> Column {
    Column {
        title,
        width,
        min_width,
        right,
        enabled: true,
        optional: false,
    }
}

pub(super) const COLUMNS: [Column; 6] = [
    column("Last seen", Some(84.0), 84.0, false),
    column("Type", Some(100.0), 100.0, false),
    column("Reason", Some(150.0), 150.0, false),
    column("Object", Some(250.0), 250.0, false),
    column("Message", None, 220.0, false),
    column("Count", Some(64.0), 64.0, true),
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

/// The word on the pill, as the server wrote it, made safe to draw.
fn type_word(event_type: &EventType) -> String {
    match event_type {
        EventType::Normal => "Normal".to_owned(),
        EventType::Warning => "Warning".to_owned(),
        EventType::Other(other) => sanitize_log_text(other.clone()),
    }
}

/// Newest first; events with no last-seen time last; then namespace, object name, kind, reason
/// and message, so the same events always come out in the same order (rule A7).
fn compare(a: &EventRow, b: &EventRow) -> Ordering {
    // `None < Some`, so reversing puts the newest first and the unknown ones at the end.
    let by_time = Reverse(a.last_seen).cmp(&Reverse(b.last_seen));
    by_time
        .then_with(|| a.namespace.cmp(&b.namespace))
        .then_with(|| a.involved.1.cmp(&b.involved.1))
        .then_with(|| a.involved.0.cmp(&b.involved.0))
        .then_with(|| a.reason.cmp(&b.reason))
        .then_with(|| a.message.cmp(&b.message))
}

/// Whether `row` contains `needle` (already lower case) in its reason, object or message.
fn matches(row: &EventRow, needle: &str) -> bool {
    [
        row.reason.as_str(),
        row.involved.0.as_str(),
        row.involved.1.as_str(),
        row.message.as_str(),
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(needle))
}

/// The rows to show: warnings only if asked, those matching `filter` (ignoring case), in display
/// order.
pub(super) fn visible<'a>(
    rows: &'a [EventRow],
    filter: &str,
    warnings_only: bool,
) -> Vec<&'a EventRow> {
    let needle = filter.trim().to_lowercase();
    let mut shown: Vec<&EventRow> = rows
        .iter()
        .filter(|r| !warnings_only || r.event_type == EventType::Warning)
        .filter(|r| needle.is_empty() || matches(r, &needle))
        .collect();
    shown.sort_by(|a, b| compare(a, b));
    shown
}

/// Draws the table; a click on an object's name is put in `open`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    shown: &[&EventRow],
    open: &mut Option<Target>,
) {
    let spec = TableSpec {
        id: "events-table",
        columns: &COLUMNS,
        // The order is the rule above, not a column the user picked: no arrow.
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: shown.len(),
    };
    table::show(ui, &ctx.theme, &spec, &|_| false, &mut |ui, row, col| {
        if let Some(event) = shown.get(row) {
            cell(ui, ctx, event, col, open);
        }
    });
}

fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    event: &EventRow,
    col: usize,
    open: &mut Option<Target>,
) {
    let p = ctx.theme.palette;
    match col {
        LAST_SEEN => text_cell(
            ui,
            RichText::new(
                event
                    .last_seen
                    .map_or_else(|| "unknown".to_owned(), |at| age_since(at, ctx.view.now)),
            )
            .color(p.ink_3),
        ),
        TYPE => {
            pill(
                ui,
                &p,
                type_tone(&event.event_type),
                &type_word(&event.event_type),
            );
        }
        REASON => text_cell(
            ui,
            RichText::new(sanitize_log_text(event.reason.clone())).color(p.ink),
        ),
        OBJECT => {
            let (kind, name) = &event.involved;
            let label = sanitize_log_text(format!("{kind}/{name}"));
            let target = link::for_event(kind, &event.namespace, name);
            let mut sub = sanitize_log_text(event.namespace.clone());
            if let Some(old) = as_of(ui.ctx(), &event.namespace) {
                sub = format!("{sub} \u{b7} {old}");
            }
            link::object_cell(ui, &ctx.theme, &label, target.as_ref(), &sub, open);
        }
        MESSAGE => {
            // One line, cut at the cell edge; the whole message is in the tooltip. The text is the
            // cluster's, so control characters are dropped before it is drawn (rule D5).
            let message = sanitize_log_text(event.message.clone());
            text_cell_response(ui, RichText::new(&message).color(p.ink_2)).on_hover_text(&message);
        }
        COUNT => text_cell(ui, RichText::new(event.count.to_string()).color(p.ink)),
        _ => {}
    }
}
