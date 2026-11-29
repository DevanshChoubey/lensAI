//! The Custom resources screen (`SCREENS.crds` and `kindDetail` for `crds` in
//! `design/mock/index.html`): the kinds discovery found, grouped by API group, and beside them,
//! when a kind is opened, a panel with its instances and the printer columns the server sent.
//!
//! - Discovery is one read the app makes when the context opens ([`Feeds::discovery`]). While it
//!   has not answered, or when it was refused, failed, is unsupported or is partial, the screen
//!   says so in words (rule A1); it never shows an empty grid for those.
//! - A kind opens with [`Request::WatchCustom`], repeated every frame while it is open (the app
//!   ignores a repeat) and withdrawn with `WatchCustom(None)` when the panel is closed. The app
//!   drops the watch by itself when the screen is left or the context switches (rule D4).
//! - A forbidden kind is marked and can be opened, but opening it says "forbidden" and opens no
//!   watch: a list RBAC refuses is not an empty list.
//! - Instances use the columns that travel with the rows ([`lens_core::CustomList`]); cells are
//!   drawn by variant only and columns sort by `Cell::sort_key` (rule C5). The mock's panel has
//!   no per-instance detail, so a row can be selected and nothing more.
//! - Counts per kind are not shown: discovery does not count instances, and a number the engine
//!   did not return is a number made up (the mock's counts are sample data).

mod groups;
mod panel;
#[cfg(test)]
mod tests;

use super::table::Sort;
use super::{Feeds, Request};
use crate::shell::ContentCtx;
use egui::{Rect, Stroke, Ui, UiBuilder};
use lens_core::{Access, ContextId, CrdKind};

/// Width of the panel when the table needs no more (`.split{grid-template-columns:... 380px}`).
const PANEL_WIDTH: f32 = 380.0;
/// The panel takes at most this share of the width, so the groups stay in view.
const PANEL_SHARE: f32 = 0.6;
/// Below this width the panel takes the whole width and the groups are behind it.
const NARROWEST_SPLIT: f32 = 760.0;
/// The gap between the kinds and the panel.
const GUTTER: f32 = 16.0;

/// An instance, named by where it lives.
type RowKey = (Option<String>, String);

/// What the screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    /// The context the rest was made in; another context starts afresh.
    context: Option<ContextId>,
    /// The kind whose panel is open.
    open: Option<CrdKind>,
    /// The kind filter above the groups.
    filter: String,
    sort: Sort,
    selected: Option<RowKey>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            context: None,
            open: None,
            filter: String::new(),
            sort: Sort {
                column: 0,
                descending: false,
            },
            selected: None,
        }
    }
}

impl State {
    /// Starts afresh when the open context is not the one this state was made in: an open kind
    /// and a selection belong to one context.
    fn enter(&mut self, current: Option<&ContextId>) {
        if self.context.as_ref() != current {
            *self = Self {
                context: current.cloned(),
                ..Self::default()
            };
        }
    }

    /// Opens `crd`'s panel, with a fresh sort and no selection.
    fn open(&mut self, crd: CrdKind) {
        self.open = Some(crd);
        self.sort = Self::default().sort;
        self.selected = None;
    }
}

/// Draws the screen's body: the groups and, when a kind is open, its panel on the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    let full = ui.available_rect_before_wrap();
    let Some(crd) = state.open.clone() else {
        if let Some(picked) = groups::show(ui, ctx, &mut state.filter, feeds.discovery, None) {
            open(state, picked, out);
        }
        return;
    };
    // The watch is asked for every frame while the panel is open: a repeat changes nothing.
    // A feed of another kind is the one the app has not replaced yet: connecting, not rows.
    let feed = feeds.custom.as_ref().filter(|(open, _)| **open == crd);
    if crd.access == Access::Listable && feeds.custom.as_ref().map(|(open, _)| *open) != Some(&crd)
    {
        out.push(Request::WatchCustom(Some(crd.clone())));
    }
    let wanted = panel::wanted_width(feed.as_ref().and_then(|(_, f)| f.result));
    let width = if full.width() < NARROWEST_SPLIT {
        full.width()
    } else {
        wanted.clamp(PANEL_WIDTH, (full.width() * PANEL_SHARE).max(PANEL_WIDTH))
    };
    let area = Rect::from_min_max(egui::pos2(full.right() - width, full.top()), full.max);
    if width < full.width() {
        let left = Rect::from_min_max(full.min, egui::pos2(area.left() - GUTTER, full.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            if let Some(picked) =
                groups::show(ui, ctx, &mut state.filter, feeds.discovery, Some(&crd))
            {
                open(state, picked, out);
            }
        });
    }
    let p = ctx.theme.palette;
    ui.painter().rect_filled(area, 0.0, p.sheet);
    ui.painter()
        .vline(area.left(), area.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        let feed = feed.as_ref().map(|(_, feed)| feed);
        if panel::show(ui, ctx, state, &crd, feed) == Some(panel::Event::Close) {
            state.open = None;
            state.selected = None;
            out.push(Request::WatchCustom(None));
        }
    });
}

/// Opens the panel of `crd`. A forbidden kind opens no watch, and one that was being watched
/// stops.
fn open(state: &mut State, crd: CrdKind, out: &mut Vec<Request>) {
    if state.open.as_ref() == Some(&crd) {
        return;
    }
    if crd.access == Access::Forbidden {
        out.push(Request::WatchCustom(None));
    }
    state.open(crd);
}
