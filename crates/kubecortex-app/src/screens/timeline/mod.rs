//! The Timeline screen (`SCREENS.timeline` in `design/mock/index.html`, Wave 40): the cluster's
//! events and the spec and status changes the app saw, newest first, in one feed.
//!
//! - Every row, count and filter result is `Api::timeline` (rule C5): the screen draws it. Events
//!   are the API server's own and come from the Events feed; changes are the saved history, kept
//!   per context on this computer (7 days or 50 MiB, the oldest dropped first).
//! - Filters: namespace, kind, warnings only, and 15 min / 1 hour / 6 hours.
//! - A change row has a Diff toggle. A Secret change shows key names and sizes only (rule D7).
//! - A row's object opens in the side pane (its rows here, and Open in its list).
//! - Store states: a file that cannot be read, or from another schema, is one compact line; the
//!   events still show and nothing is deleted. Events forbidden in some namespaces are named in
//!   one compact line whose Details open a pane.

mod controls;
mod pane;
mod rows;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_pane;

pub(super) use controls::{bare_picker, seg};
use controls::{flow, picker, seg_width, text_width};

use super::checks_ui::{LineTone, line};
use super::events::Target;
use super::side_pane::{self, Pane};
use super::states::{self, Body, Tone};
use super::{Feeds, Request};
use crate::shell::ContentCtx;
use crate::theme;
use egui::{RichText, ScrollArea, Ui};
use kubecortex_api::history_store::StoreStatus;
use kubecortex_api::timeline::{EventsIn, TimelineFilter, TimelineRange, TimelineView};
use kubecortex_core::{ContextId, ResultScope, sanitize_log_text};
use std::collections::BTreeSet;

/// The most rows drawn at once; a line says how many more match.
const MOST_ROWS: usize = 500;

/// What a pane is open on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    /// One object of the feed.
    Object {
        /// Its namespace.
        namespace: Option<String>,
        /// Its kind as written on the row.
        kind: String,
        /// Its name.
        name: String,
    },
    /// What could not be read (events forbidden in some namespaces).
    Read,
}

/// What the Timeline remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    filter: TimelineFilter,
    /// Rows whose diff is open.
    diffs: BTreeSet<String>,
    pane: Pane<Key>,
    /// The context whose saved history this screen has asked for.
    asked: Option<ContextId>,
}

/// The events as the screen takes them: the rows, and what was left out of them.
struct EventsRead<'a> {
    rows: &'a [kubecortex_core::EventRow],
    /// What the events watch did not cover (forbidden namespaces), named.
    missing: Vec<String>,
    /// Why no event could be read at all, in words.
    unavailable: Option<String>,
}

fn events_read<'a>(feeds: &'a Feeds<'_>) -> EventsRead<'a> {
    match states::classify(feeds.events.result) {
        Body::Rows { rows, missing, .. } => EventsRead {
            rows,
            missing: missing.and_then(ResultScope::missing).unwrap_or_default(),
            unavailable: None,
        },
        Body::Connecting => EventsRead {
            rows: &[],
            missing: Vec::new(),
            unavailable: Some("the events are still being read".to_owned()),
        },
        Body::Forbidden(e) | Body::Failed(e) => EventsRead {
            rows: &[],
            missing: Vec::new(),
            unavailable: Some(e.message.clone()),
        },
        Body::Unsupported(reason) => EventsRead {
            rows: &[],
            missing: Vec::new(),
            unavailable: Some(reason.to_owned()),
        },
    }
}

/// Tenths of a MiB, as `3.4`: integers only.
pub(crate) fn mib(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1024 * 1024);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Draws the Timeline's body.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let Some(context) = ctx.view.current.cloned() else {
        ui.label(RichText::new("Open a context to see its timeline.").color(p.ink_3));
        return;
    };
    if state.asked.as_ref() != Some(&context) {
        state.asked = Some(context.clone());
        state.pane.close();
        // Reads the saved history's file on the runtime; the answer repaints the screen.
        drop(feeds.api.open_history(&context));
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.pane.escape();
    }
    let events = events_read(feeds);
    let mut view = feeds
        .api
        .timeline(&context, EventsIn { rows: events.rows }, &state.filter);
    // Offered values stay offered while chosen, even when the range holds none of them.
    for (chosen, list) in [
        (&state.filter.namespace, &mut view.namespaces),
        (&state.filter.kind, &mut view.kinds),
    ] {
        if let Some(c) = chosen
            && !list.contains(c)
        {
            list.push(c.clone());
            list.sort();
        }
    }
    let name = super::context_name(ctx).to_owned();
    let Some(key) = state.pane.key().cloned() else {
        main(ui, ctx, state, (&view, &events), &name, out);
        return;
    };
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| {
        main(ui, ctx, state, (&view, &events), &name, out);
    });
    let event = split.pane_ui(ui, &theme, ("Timeline", "Close details"), |ui| {
        pane::show(
            ui,
            ctx,
            &key,
            (&view, &events.missing),
            (feeds, &context, &state.filter),
            out,
        );
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

fn main(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (view, events): (&TimelineView, &EventsRead<'_>),
    context: &str,
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    toolbar(ui, &theme, state, view);
    ui.add_space(8.0);
    notes(ui, ctx, state, (view, events), context);
    ui.add_space(8.0);
    if view.in_range == 0 {
        let since = view.saved_since.map_or_else(
            || "no change has been saved yet".to_owned(),
            |t| {
                format!(
                    "saved changes begin at {}",
                    crate::shell::format_hms(t, ctx.view.zone)
                )
            },
        );
        states::card(
            ui,
            &theme,
            Tone::Quiet,
            egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE,
            &format!("Nothing in the last {}", state.filter.range.words()),
            &[format!(
                "The API server holds no events and KubeCortex AI has no saved spec or status change in {context}. This is the cluster, not a filter: events reach back about an hour and {since}."
            )],
        );
        return;
    }
    if view.rows.is_empty() {
        ui.label(
            RichText::new(format!(
                "No timeline entries match these filters ({} in the last {}).",
                view.in_range,
                state.filter.range.words()
            ))
            .color(p.ink_3),
        );
        return;
    }
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            rows::table(ui, ctx, state, view, out);
            if view.rows.len() > MOST_ROWS {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "The newest {MOST_ROWS} of {} matching entries are shown; narrow the filters to see the rest.",
                        view.rows.len()
                    ))
                    .color(p.ink_3),
                );
            }
        });
}

/// The filters: namespace, kind, warnings only, range and the count, in rows that fit the list's
/// width (beside a pane they wrap, as the mock's header does; none is dropped).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn toolbar(ui: &mut Ui, theme: &theme::Theme, state: &mut State, view: &TimelineView) {
    let p = theme.palette;
    let room = ui.available_width();
    let gap = 10.0;
    // Narrower drop-downs when the list is narrow (beside a pane).
    let combo = if room >= 480.0 { 150.0 } else { 120.0 };
    let ranges: Vec<(TimelineRange, &str)> =
        TimelineRange::ALL.iter().map(|r| (*r, r.label())).collect();
    let range_words: Vec<&str> = ranges.iter().map(|(_, w)| *w).collect();
    let count = format!("{} of {} entries", view.rows.len(), view.in_range);
    let widths = [
        text_width(ui, "Namespace") + gap + combo,
        text_width(ui, "Kind") + gap + combo,
        seg_width(ui, &["All", "Warnings only"]),
        seg_width(ui, &range_words),
        text_width(ui, &count),
    ];
    let mut ns: Vec<(String, String)> = vec![(String::new(), "All namespaces".to_owned())];
    ns.extend(view.namespaces.iter().map(|n| (n.clone(), n.clone())));
    let mut kinds: Vec<(String, String)> = vec![(String::new(), "All kinds".to_owned())];
    kinds.extend(view.kinds.iter().map(|k| (k.clone(), k.clone())));
    for row in flow(&widths, room, gap) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for part in row {
                match part {
                    0 => {
                        let cur = state.filter.namespace.clone().unwrap_or_default();
                        let id = ("tl-ns", "Namespace");
                        if let Some(v) = picker(ui, theme, id, &cur, (&ns, combo)) {
                            state.filter.namespace = (!v.is_empty()).then_some(v);
                        }
                    }
                    1 => {
                        let cur = state.filter.kind.clone().unwrap_or_default();
                        let id = ("tl-kind", "Kind");
                        if let Some(v) = picker(ui, theme, id, &cur, (&kinds, combo)) {
                            state.filter.kind = (!v.is_empty()).then_some(v);
                        }
                    }
                    2 => {
                        let mut warnings = state.filter.warnings_only;
                        let options = [(false, "All"), (true, "Warnings only")];
                        seg(ui, theme, "Show", &mut warnings, &options);
                        state.filter.warnings_only = warnings;
                    }
                    3 => {
                        let mut range = state.filter.range;
                        seg(ui, theme, "Time range", &mut range, &ranges);
                        state.filter.range = range;
                    }
                    _ => {
                        ui.label(RichText::new(&count).color(p.ink_3));
                    }
                }
            }
        });
    }
}

/// The one line for a saved history that cannot be used: unreadable, or from another schema.
fn store_lines(ui: &mut Ui, theme: &theme::Theme, view: &TimelineView, context: &str) {
    match &view.store {
        Some(StoreStatus::Unreadable { reason }) => {
            ui.add_space(4.0);
            line(
                ui,
                theme,
                LineTone::Warn,
                egui_phosphor::regular::DATABASE,
                &format!(
                    "Saved changes could not be read for {context}: {}. Only events are shown. The file was not changed or deleted; Settings > Context > Saved history has Clear history, which starts a new store.",
                    sanitize_log_text(reason.clone())
                ),
            );
        }
        Some(StoreStatus::OtherSchema { found }) => {
            ui.add_space(4.0);
            let age = if *found < kubecortex_api::history_store::SCHEMA_VERSION {
                "an older"
            } else {
                "a newer"
            };
            line(
                ui,
                theme,
                LineTone::Warn,
                egui_phosphor::regular::DATABASE,
                &format!(
                    "Saved changes were written by {age} version (schema {found}, this build reads {}), so they are not shown. Events are. The file was not changed or deleted; Settings > Context > Saved history has Clear history, which starts a new store.",
                    kubecortex_api::history_store::SCHEMA_VERSION
                ),
            );
        }
        Some(StoreStatus::Readable | StoreStatus::SessionOnly) | None => {}
    }
}

/// The compact lines above the feed: what the feed is made of, and what it is missing.
fn notes(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (view, events): (&TimelineView, &EventsRead<'_>),
    context: &str,
) {
    let theme = ctx.theme;
    let zone = ctx.view.zone;
    let history = match &view.store {
        None => "Reading the saved changes.".to_owned(),
        Some(StoreStatus::SessionOnly) => String::from(
            "Events are what the API server still holds, about the last hour. Spec and status changes are what KubeCortex AI saw while it was open; no data folder is available, so they are kept in memory until the app closes. Newest first.",
        ),
        Some(StoreStatus::Readable) => {
            format!(
                "Events are what the API server still holds, about the last hour. Spec and status changes are what KubeCortex AI saw while it was open; they are kept on this computer, in the app's data folder, for 7 days ({} MiB of {} MiB for {context}). Newest first.",
                mib(view.store_bytes),
                mib(view.store_cap_bytes)
            )
        }
        Some(StoreStatus::Unreadable { .. } | StoreStatus::OtherSchema { .. }) => {
            "Events are what the API server still holds, about the last hour. Newest first."
                .to_owned()
        }
    };
    line(
        ui,
        &theme,
        LineTone::Info,
        egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE,
        &history,
    );
    store_lines(ui, &theme, view, context);
    if state.filter.range == TimelineRange::Hours6 {
        ui.add_space(4.0);
        let first = view.saved_since.map_or_else(
            || "no change has been saved yet".to_owned(),
            |t| {
                format!(
                    "the first of those was saved at {}",
                    crate::shell::format_hms(t, zone)
                )
            },
        );
        line(
            ui,
            &theme,
            LineTone::Info,
            egui_phosphor::regular::INFO,
            &format!(
                "Events reach back about an hour and nothing else is known before saved changes begin, so 6 hours adds only saved changes: {first}."
            ),
        );
    }
    if !events.missing.is_empty() {
        ui.add_space(4.0);
        if partial_line(ui, ctx, events) {
            state.pane.select(Key::Read);
        }
    } else if let Some(why) = &events.unavailable {
        ui.add_space(4.0);
        line(
            ui,
            &theme,
            LineTone::Warn,
            egui_phosphor::regular::LOCK_SIMPLE,
            &format!(
                "Events could not be read: {}. Saved changes are still shown.",
                sanitize_log_text(why.clone())
            ),
        );
    }
    if view.undated_events > 0 {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{} events carry no time, so they cannot be placed in this feed.",
                view.undated_events
            ))
            .size(12.0)
            .color(theme.palette.ink_3),
        );
    }
}

/// The one line for events forbidden in some namespaces; true when its Details was pressed.
fn partial_line(ui: &mut Ui, ctx: &ContentCtx<'_>, events: &EventsRead<'_>) -> bool {
    let theme = ctx.theme;
    let p = theme.palette;
    let names = events
        .missing
        .iter()
        .map(|m| sanitize_log_text(m.clone()))
        .collect::<Vec<_>>()
        .join(", ");
    let n = events.missing.len();
    let text = format!(
        "Events: no access in {n} {} ({names}), so events there are missing, not zero; changes there are still shown.",
        if n == 1 { "place" } else { "places" },
    );
    let mut details = false;
    egui::Frame::new()
        .fill(p.warn_soft)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(egui_phosphor::regular::LOCK_SIMPLE)
                        .size(15.0)
                        .color(p.warn),
                );
                ui.label(RichText::new(text).color(p.ink));
                details = ui
                    .add(egui::Button::new(RichText::new("Details").color(p.info)).frame(false))
                    .clicked();
            });
        });
    details
}

/// What a row's object opens: the target of its kind, when the app has one.
pub(super) fn target_of(namespace: Option<&str>, kind: &str, name: &str) -> Option<Target> {
    super::events::link_for_event(kind, namespace.unwrap_or(""), name)
}
