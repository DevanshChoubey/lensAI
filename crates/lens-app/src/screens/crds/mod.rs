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
//! - Keys: the keymap's `Scope::Kinds`, as on the generic lists. With no panel open, `Rows` moves
//!   a cursor over the kinds as shown, `Open` opens the cursor's kind and `Filter` focuses the
//!   kind filter. With a panel open, `Rows` moves the selection over the instances, `Esc` closes
//!   the panel (one thing per press) and `Open` does nothing, as an instance has no detail.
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
    /// The kind the keys are on, in the groups; highlighted, opened by `Open`.
    cursor: Option<CrdKind>,
    /// What the keys asked of the next frame ([`State::key`]).
    keys: Keys,
}

/// The keymap's actions, waiting for the frame that knows the rows as shown.
#[derive(Debug, Clone, Copy, Default)]
struct Keys {
    /// Rows to move by: negative is up.
    step: i32,
    /// `Open` was pressed.
    open: bool,
    /// `Filter` was pressed.
    focus_filter: bool,
    /// `Esc` was pressed.
    close: bool,
}

/// What the groups do with the keys of one frame.
#[derive(Debug, Default)]
pub(super) struct Nav {
    /// Rows to move the cursor by.
    pub step: i32,
    /// Open the cursor's kind.
    pub open: bool,
    /// Put the text cursor in the filter.
    pub focus_filter: bool,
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
            cursor: None,
            keys: Keys::default(),
        }
    }
}

impl State {
    /// Takes a key of the keymap's `Scope::Kinds`; the next frame applies it to the rows as shown.
    pub(crate) fn key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action;
        match key {
            Action::Up => self.keys.step -= 1,
            Action::Down => self.keys.step += 1,
            Action::Open => self.keys.open = true,
            Action::FocusFilter => self.keys.focus_filter = true,
            Action::CloseDetail => self.keys.close = true,
            Action::OpenPalette
            | Action::OpenKeymap
            | Action::ToggleTheme
            | Action::SwitchContext(_)
            | Action::Go(_)
            | Action::OpenLogs
            | Action::ShowYaml
            | Action::EditYaml
            | Action::ToggleDock
            | Action::ToggleAssistant
            | Action::Lock
            | Action::OpenSettings
            | Action::CloseEditor
            | Action::OpenShell
            | Action::DryRun
            | Action::ApplyEdit
            | Action::DeleteSelected
            | Action::Back
            | Action::Close => {}
        }
    }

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
        self.cursor = Some(crd.clone());
        self.open = Some(crd);
        self.sort = Self::default().sort;
        self.selected = None;
    }
}

/// The index `step` rows from `at` in a list of `len`, clamped to its ends; the first row when
/// nothing is at `at` (the keymap's `Rows`, as on the other lists). `None` for an empty list.
pub(super) fn step_index(at: Option<usize>, step: i32, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(at.map_or(0, |i| {
        let moved = i64::try_from(i).unwrap_or(0) + i64::from(step);
        usize::try_from(moved.max(0)).unwrap_or(0).min(last)
    }))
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
    let keys = std::mem::take(&mut state.keys);
    let Some(crd) = state.open.clone() else {
        let mut nav = Nav {
            step: keys.step,
            open: keys.open,
            focus_filter: keys.focus_filter,
        };
        let groups = groups::show(
            ui,
            ctx,
            (&mut state.filter, &mut state.cursor),
            feeds.discovery,
            None,
            &mut nav,
        );
        if let Some(picked) = groups {
            open(state, picked, out);
        }
        return;
    };
    // With a panel open the keys act on its instances; `Esc` closes it.
    state.keys = Keys {
        close: false,
        open: false,
        ..keys
    };
    if keys.close {
        state.open = None;
        state.selected = None;
        state.keys = Keys::default();
        out.push(Request::WatchCustom(None));
        return show(ui, ctx, state, feeds, out);
    }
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
            let mut nav = Nav {
                focus_filter: std::mem::take(&mut state.keys.focus_filter),
                ..Nav::default()
            };
            let picked = groups::show(
                ui,
                ctx,
                (&mut state.filter, &mut state.cursor),
                feeds.discovery,
                Some(&crd),
                &mut nav,
            );
            if let Some(picked) = picked {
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
    // Rows that were not there to move over are not kept for a later frame.
    state.keys = Keys::default();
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
