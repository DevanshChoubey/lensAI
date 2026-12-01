//! The Events screen (`SCREENS.events` in `design/mock/index.html`): a table of the cluster's
//! events, a filter box, an All / Warnings switch and the Reasons panel.
//!
//! - Rows come from `feeds.events` as the engine gave them. The screen filters them and puts them
//!   in a fixed order: newest last-seen first, unknown times last, then namespace and object name
//!   (rule A7; see [`list::visible`]). It never counts: the Reasons panel is
//!   `Api::event_reasons` (rule C5), asked with the same Warnings switch as the table.
//! - The reason, object and message are the cluster's own text and are made safe to draw
//!   (rule D5). The Reasons counts cover every event, so they do not follow the text filter; the
//!   panel says so while a filter is set.
//! - A click on an object that has somewhere to go is left in [`State`] for the app (see
//!   [`link::Target`]); the screen never navigates by itself.
//! - Every state of the watch is its own screen through [`states`]: connecting, forbidden,
//!   failed, unsupported, partial (a banner over the rows) and empty.

mod link;
mod list;
mod reasons;
#[cfg(test)]
pub(super) mod rig;
#[cfg(test)]
mod tests;

use super::states::{self, Body, Tone};
use super::{Feeds, Request, context_name, scope_words, search_box};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{Button, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};
use lensai_core::EventRow;

pub(crate) use link::Target;
pub(super) use link::{for_event as link_for_event, for_object as link_for_object, object_cell};

/// What the Events screen remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// Only Warning events (the "Warnings" side of the switch).
    pub(super) warnings_only: bool,
    /// The filter text.
    pub(super) filter: String,
    /// The object the user clicked, for the app to open ([`Request::Open`]).
    pub(super) open: Option<Target>,
}

/// Draws the Events screen's body: the freshness line, then the list or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    _out: &mut Vec<Request>,
) {
    ctx.list_freshness_line(
        ui,
        feeds.events.result,
        ("event", "events"),
        feeds.events.started,
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let context = context_name(ctx).to_owned();
    let scope = scope_words(ctx.view.scope).to_owned();
    match states::classify(feeds.events.result) {
        Body::Connecting => states::loading(
            ui,
            theme,
            ("events", &context),
            &list::COLUMNS,
            feeds.events.started,
        ),
        Body::Forbidden(error) => states::forbidden(ui, theme, "events", &context, &scope, error),
        Body::Failed(error) => states::failed(ui, theme, "events", &context, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "events", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if rows.is_empty() {
                empty(ui, theme, &scope, live, missing);
            } else {
                with_rows(ui, ctx, state, feeds, rows, missing);
            }
        }
    }
}

/// No events at all: a value that says what it rests on, or a partial one that says it is not
/// the same as none (rule A1).
fn empty(ui: &mut Ui, theme: &Theme, scope: &str, live: bool, missing: Option<&[String]>) {
    if let Some(missing) = missing {
        states::partial_notice(ui, theme, "events", missing);
        states::empty_but_partial(ui, theme, "events");
    } else {
        states::empty(ui, theme, "events", scope, live);
    }
}

/// The toolbar, the banner for a partial list, then the Reasons panel beside the table.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn with_rows(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    rows: &[EventRow],
    missing: Option<&[String]>,
) {
    let theme = &ctx.theme;
    ui.horizontal(|ui| {
        search_box(
            ui,
            theme,
            &mut state.filter,
            "Filter by reason, object or message",
        );
        ui.add_space(8.0);
        switch(ui, theme, &mut state.warnings_only);
    });
    ui.add_space(12.0);
    if let Some(missing) = missing {
        states::partial_notice(ui, theme, "events", missing);
    }
    let shown = list::visible(rows, &state.filter, state.warnings_only);
    let counts = feeds
        .events
        .watch
        .and_then(|watch| feeds.api.event_reasons(watch, state.warnings_only));
    let filtered = !state.filter.trim().is_empty();
    // The panel on the left, the table on the rest of the width and height (`.grid`).
    let rect = ui.available_rect_before_wrap();
    let split = rect.left() + reasons::WIDTH;
    let panel = egui::Rect::from_min_max(rect.min, egui::pos2(split, rect.bottom()));
    let main = egui::Rect::from_min_max(egui::pos2(split + 14.0, rect.top()), rect.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(panel), |ui| {
        reasons::show(ui, theme, counts.as_ref(), state.warnings_only, filtered);
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| {
        if shown.is_empty() {
            nothing_shown(ui, theme, state);
        } else {
            list::show(ui, ctx, &shown, &mut state.open);
        }
    });
}

/// The rows exist but the switch or the filter hides every one: not an empty list.
fn nothing_shown(ui: &mut Ui, theme: &Theme, state: &State) {
    let filter = state.filter.trim();
    let (title, line) = match (state.warnings_only, filter.is_empty()) {
        (true, true) => (
            "No warning events".to_owned(),
            "The list has events, but none of them is a warning. Switch to All to see them."
                .to_owned(),
        ),
        (true, false) => (
            format!("No warning events match \u{201c}{filter}\u{201d}"),
            "Switch to All or clear the filter to see more.".to_owned(),
        ),
        (false, _) => (
            format!("No events match \u{201c}{filter}\u{201d}"),
            "Clear the filter to see the whole list.".to_owned(),
        ),
    };
    states::card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::MAGNIFYING_GLASS,
        &title,
        &[line],
    );
}

/// The All / Warnings switch (`.seg`).
fn switch(ui: &mut Ui, theme: &Theme, warnings_only: &mut bool) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (label, value) in [("All", false), ("Warnings", true)] {
                    let on = *warnings_only == value;
                    let button =
                        Button::new(RichText::new(label).color(if on { p.ink } else { p.ink_2 }))
                            .fill(if on {
                                p.sheet
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(0.0, 24.0));
                    if ui.add(button).clicked() {
                        *warnings_only = value;
                    }
                }
            });
        });
}
