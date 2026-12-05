//! The Custom resources screen (`SCREENS.crds` and `kindDetail` for `crds` in
//! `design/mock/index.html`): the kinds discovery found, grouped by API group, and beside them,
//! when a kind is opened, the shared object side pane ([`super::side_pane`]) with its instances and
//! the printer columns the server sent.
//!
//! - Discovery is one read the app makes when the context opens ([`Feeds::discovery`]). While it
//!   has not answered, or when it was refused, failed, is unsupported or is partial, the screen
//!   says so in words (rule A1); it never shows an empty grid for those.
//! - A kind opens with [`Request::WatchCustom`], repeated every frame while it is open (the app
//!   ignores a repeat) and withdrawn with `WatchCustom(None)` when the panel is closed. The app
//!   drops the watch by itself when the screen is left or the context switches (rule D4).
//! - A forbidden kind is marked and can be opened, but opening it says "forbidden" and opens no
//!   watch: a list RBAC refuses is not an empty list.
//! - Instances use the columns that travel with the rows ([`kubecortex_core::CustomList`]); cells are
//!   drawn by variant only and columns sort by `Cell::sort_key` (rule C5). The mock's panel has
//!   no per-instance detail, so a row can be selected and nothing more.
//! - Keys: the keymap's `Scope::Kinds`, as on the generic lists. With no pane open, `Rows` moves
//!   a cursor over the kinds as shown, `Open` opens the cursor's kind and `Filter` focuses the
//!   kind filter. With a pane open, `Rows` moves the selection over the instances, `Open`
//!   expands the pane and `Esc` steps it back, then closes it (one thing per press). A click on a
//!   kind opens its pane and a double click expands it, as on every list.
//! - Counts per kind are not shown: discovery does not count instances, and a number the engine
//!   did not return is a number made up (the mock's counts are sample data).

mod groups;
mod instance;
mod panel;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_w18;

use super::side_pane::{self, Pane};
use super::table::Sort;
use super::{Feeds, Request};
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_core::{Access, ContextId, CrdKind};

/// An instance, named by where it lives.
type RowKey = (Option<String>, String);

/// What the screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    /// The context the rest was made in; another context starts afresh.
    context: Option<ContextId>,
    /// The kind whose side pane is open, and whether it is expanded ([`side_pane`]).
    pane: Pane<CrdKind>,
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
            pane: Pane::default(),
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
            | Action::Ux(_)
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

    /// Opens `crd`'s pane, with a fresh sort and no selection.
    fn open(&mut self, crd: CrdKind) {
        self.cursor = Some(crd.clone());
        self.pane.select(crd);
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

/// Draws the screen's body: the groups and, when a kind is open, its side pane.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    let keys = std::mem::take(&mut state.keys);
    // Esc steps the pane back, whatever else is on screen; the last step closes it.
    if keys.close && state.pane.escape() {
        state.selected = None;
        out.push(Request::WatchCustom(None));
    }
    let Some(crd) = state.pane.key().cloned() else {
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
        pick(ui, state, groups, out);
        return;
    };
    // With a pane open the keys act on its instances; Enter expands it.
    state.keys = Keys {
        close: false,
        open: false,
        ..keys
    };
    if keys.open {
        state.pane.apply(side_pane::Event::Expand);
    }
    // The watch is asked for every frame while the pane is open: a repeat changes nothing.
    // A feed of another kind is the one the app has not replaced yet: connecting, not rows.
    let feed = feeds.custom.as_ref().filter(|(open, _)| **open == crd);
    if crd.access == Access::Listable && feeds.custom.as_ref().map(|(open, _)| *open) != Some(&crd)
    {
        out.push(Request::WatchCustom(Some(crd.clone())));
    }
    let theme = ctx.theme;
    let wanted = panel::wanted_width(feed.as_ref().and_then(|(_, f)| f.result));
    let split = side_pane::begin_wanting(ui, state.pane.mode(), wanted);
    split.list_ui(ui, |ui| {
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
        pick(ui, state, picked, out);
    });
    let event = split.pane_ui(ui, &theme, ("Custom resource", "Close details"), |ui| {
        let feed = feed.as_ref().map(|(_, feed)| feed);
        let (above, below) = instance::split(ui, state.selected.is_some());
        if below == Some(above) {
            panel::step(ui, state, feed);
        } else {
            ui.scope_builder(egui::UiBuilder::new().max_rect(above), |ui| {
                panel::show(ui, ctx, state, &crd, feed);
            });
        }
        if let Some(room) = below {
            instance::show(ui, ctx, state, (feeds.api, &crd), room);
        }
    });
    if let Some(event) = event {
        if event == side_pane::Event::Close {
            state.selected = None;
            out.push(Request::WatchCustom(None));
        }
        state.pane.apply(event);
    }
    // Rows that were not there to move over are not kept for a later frame.
    state.keys = Keys::default();
}

/// Opens the kind that was clicked, if one was; a double click also expands its pane.
fn pick(ui: &Ui, state: &mut State, picked: Option<CrdKind>, out: &mut Vec<Request>) {
    let expand = groups::take_expand(ui.ctx());
    if let Some(picked) = picked {
        side_pane::picked(ui.ctx());
        open(state, picked, out);
        if expand {
            state.pane.apply(side_pane::Event::Expand);
        }
    }
}

/// Opens the pane of `crd`. A forbidden kind opens no watch, and one that was being watched
/// stops.
fn open(state: &mut State, crd: CrdKind, out: &mut Vec<Request>) {
    if state.pane.key() == Some(&crd) {
        return;
    }
    if crd.access == Access::Forbidden {
        out.push(Request::WatchCustom(None));
    }
    state.open(crd);
}
