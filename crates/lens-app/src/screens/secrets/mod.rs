//! The Secrets screen (`SCREENS.secrets` and the secrets part of `kindDetail` in
//! `design/mock/index.html`): the list with its keys and sizes, the detail panel with every key's
//! size and a Reveal button, and the confirmed, time-limited reveal.
//!
//! - Values are hidden. A reveal is asked for with [`Request::Reveal`], goes through the
//!   confirmation in [`crate::confirm`] (destructive style, typed name on protected contexts)
//!   and comes back only as a [`RevealView`] for the frame. This screen's state holds no value,
//!   no ticket and nothing that prints one (rule D7); it is `Clone` and `Debug` like the others.
//! - It says what the result is in words, never an empty table pretending zero (rule A1):
//!   connecting, forbidden, partial (naming what is missing), unsupported, failed, empty.
//! - Rows come from `lens-api` as given. The screen sorts them by `CellKey` and filters by name;
//!   it works nothing else out (rule C5). The mock's "Used by" fact and its "14 secrets" count are
//!   left out: no engine source for the first, and the freshness line already counts the rows.
//! - Keys: the keymap's `Scope::Kinds` (rows, open, filter, Esc), as on the generic lists.
//! - A selection, an open panel and a value belong to the context they were made in.

mod detail;
mod list;

#[cfg(test)]
mod rig;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_leaks;

use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name, scope_words, search_box};
use crate::confirm::RevealView;
use crate::shell::ContentCtx;
use egui::{Id, Rect, Stroke, Ui, UiBuilder, vec2};
use lens_core::{ContextId, ObjectRef, ResourceKind, SecretRow};

/// Width of the detail panel (`.split{grid-template-columns:minmax(0,1fr) 380px}`).
const DETAIL_WIDTH: f32 = 380.0;
/// Below this width the panel takes the whole window and the table is behind it.
const NARROWEST_SPLIT: f32 = 760.0;

/// A secret, named by where it lives. The context is part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    context: ContextId,
    namespace: String,
    name: String,
}

impl Key {
    fn of(context: &ContextId, row: &SecretRow) -> Self {
        Self {
            context: context.clone(),
            namespace: row.namespace.clone(),
            name: row.name.clone(),
        }
    }

    fn is(&self, row: &SecretRow) -> bool {
        self.namespace == row.namespace && self.name == row.name
    }

    /// The Secret this key names, for a reveal.
    fn object(&self) -> ObjectRef {
        ObjectRef {
            context: self.context.clone(),
            namespace: Some(self.namespace.clone()),
            kind: ResourceKind::Secret,
            name: self.name.clone(),
        }
    }
}

/// What the screen remembers between frames. No value, no ticket (rule D7).
#[derive(Debug, Clone)]
pub(crate) struct State {
    sort: Sort,
    filter: String,
    selected: Option<Key>,
    /// The secret whose panel is open.
    detail: Option<Key>,
    focus_filter: bool,
    /// Net Up and Down presses since the list was last drawn.
    step: i32,
    open: bool,
    close_detail: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: Sort {
                column: list::NAME,
                descending: false,
            },
            filter: String::new(),
            selected: None,
            detail: None,
            focus_filter: false,
            step: 0,
            open: false,
            close_detail: false,
        }
    }
}

impl State {
    /// Takes a key of the list scope; the list applies it when it is drawn.
    pub(crate) fn key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action;
        match key {
            Action::Up => self.step -= 1,
            Action::Down => self.step += 1,
            Action::Open => self.open = true,
            Action::FocusFilter => self.focus_filter = true,
            Action::CloseDetail => self.close_detail = true,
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

    /// Drops a selection or panel made in another context.
    fn enter(&mut self, current: Option<&ContextId>) {
        let stale = |key: &Option<Key>| {
            key.as_ref()
                .is_some_and(|key| Some(&key.context) != current)
        };
        if stale(&self.selected) {
            self.selected = None;
        }
        if stale(&self.detail) {
            self.detail = None;
        }
    }
}

/// Draws the screen's body: the freshness line, then the table or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    let feed = feeds.secrets.as_ref();
    let result = feed.and_then(|feed| feed.result);
    ctx.list_freshness_line(
        ui,
        result,
        ("secret", "secrets"),
        feed.and_then(|feed| feed.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let name = context_name(ctx).to_owned();
    let scope = scope_words(ctx.view.scope).to_owned();
    let (name, scope) = (name.as_str(), scope.as_str());
    match states::classify(result) {
        Body::Connecting => states::connecting(ui, theme, "secrets", name),
        Body::Forbidden(error) => states::forbidden(ui, theme, "secrets", name, scope, error),
        Body::Failed(error) => states::failed(ui, theme, "secrets", name, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "secrets", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "secrets", missing);
            }
            if !rows.is_empty() {
                body(ui, ctx, state, rows, feeds.reveal, out);
            } else if missing.is_some() {
                states::empty_but_partial(ui, theme, "secrets");
            } else {
                states::empty(ui, theme, "secrets", scope, live);
            }
        }
    }
}

/// The filter and table on the left and, when a panel is open, the panel on the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[SecretRow],
    reveal: RevealView<'_>,
    out: &mut Vec<Request>,
) {
    let full = ui.available_rect_before_wrap();
    if std::mem::take(&mut state.close_detail) {
        state.detail = None;
    }
    let open = state
        .detail
        .clone()
        .and_then(|key| rows.iter().find(|r| key.is(r)).map(|row| (key, row)));
    // A value is shown only in the panel of its own secret: closing the panel, opening another
    // one or losing the row hides it (rule D7).
    let shown_here = open
        .as_ref()
        .is_some_and(|(key, _)| reveal.shown.is_some_and(|s| s.target == &key.object()));
    if reveal.shown.is_some() && !shown_here {
        out.push(Request::HideReveal);
    }
    let Some((key, row)) = open else {
        list_pane(ui, ctx, state, rows);
        if let Some(key) = state.detail.clone() {
            gone_panel(ui, ctx, state, &key, full);
        }
        return;
    };
    let width = if full.width() < NARROWEST_SPLIT {
        full.width()
    } else {
        DETAIL_WIDTH
    };
    let panel = Rect::from_min_size(
        egui::pos2(full.right() - width, full.top()),
        egui::vec2(width, full.height()),
    );
    if width < full.width() {
        let left = Rect::from_min_max(full.min, egui::pos2(panel.left(), full.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            list_pane(ui, ctx, state, rows);
        });
    }
    let p = ctx.theme.palette;
    ui.painter().rect_filled(panel, 0.0, p.sheet);
    ui.painter()
        .vline(panel.left(), panel.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        match detail::show(ui, ctx, &key, row, reveal, out) {
            Some(detail::Event::Close) => state.detail = None,
            None => {}
        }
    });
}

/// The panel of a secret the latest list no longer has: said plainly (rule A1).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn gone_panel(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State, key: &Key, full: Rect) {
    let panel = Rect::from_min_max(
        egui::pos2(full.right() - DETAIL_WIDTH, full.top()),
        full.max,
    );
    let p = ctx.theme.palette;
    ui.painter().rect_filled(panel, 0.0, p.sheet);
    ui.painter()
        .vline(panel.left(), panel.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        if detail::gone(ui, ctx, key) {
            state.detail = None;
        }
    });
}

/// The room the note under the list takes: its gap and one line.
const NOTE_HEIGHT: f32 = 34.0;

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn list_pane(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, rows: &[SecretRow]) {
    let theme = ctx.theme;
    let filter = search_box(ui, &theme, &mut state.filter, "Filter by name");
    if std::mem::take(&mut state.focus_filter) {
        filter.request_focus();
    }
    ui.add_space(12.0);
    let shown = list::visible(rows, &state.filter, state.sort);
    if shown.is_empty() {
        state.step = 0;
        state.open = false;
        states::no_match(ui, &theme, "secrets", state.filter.trim());
        return;
    }
    keys(ui, state, &shown, ctx);
    // The note under the table is reserved first: the table fills whatever height is left.
    let height = (ui.available_height() - NOTE_HEIGHT).max(0.0);
    let picked = ui
        .allocate_ui(vec2(ui.available_width(), height), |ui| {
            list::show(ui, ctx, state, &shown)
        })
        .inner;
    if let Some(column) = picked.sort {
        state.sort = state.sort.clicked(column);
    }
    if let Some(key) = picked.clicked {
        state.selected = Some(key);
    }
    if let Some(key) = picked.opened {
        state.detail = Some(key);
    }
    ui.add_space(10.0);
    ui.label(
        egui::RichText::new(
            "Values stay hidden until you reveal them, and they never go to logs or the assistant.",
        )
        .color(ctx.theme.palette.ink_3),
    );
}

/// Applies the keys the keymap handed over to the list as shown.
fn keys(ui: &mut Ui, state: &mut State, shown: &[&SecretRow], ctx: &ContentCtx<'_>) {
    let step = i64::from(std::mem::take(&mut state.step));
    let enter = std::mem::take(&mut state.open);
    let Some(current) = ctx.view.current else {
        return;
    };
    if step != 0 {
        let position = state
            .selected
            .as_ref()
            .and_then(|s| shown.iter().position(|r| s.is(r)));
        let last = shown.len().saturating_sub(1);
        let target = match position {
            None => 0,
            Some(index) => usize::try_from(
                i64::try_from(index)
                    .unwrap_or(i64::MAX)
                    .saturating_add(step)
                    .max(0),
            )
            .unwrap_or(0)
            .min(last),
        };
        state.selected = shown.get(target).map(|r| Key::of(current, r));
        scroll_to(ui, target);
    }
    if enter && let Some(selected) = state.selected.clone() {
        state.detail = Some(selected);
    }
}

/// Scrolls the table so row `index` is in view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn scroll_to(ui: &Ui, index: usize) {
    let id = ui.make_persistent_id(Id::new("secrets-table"));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let top = table::row_height(ui.ctx()) * f32::from(u16::try_from(index).unwrap_or(u16::MAX));
    let view = (ui.available_height() - table::HEADER_HEIGHT).max(table::row_height(ui.ctx()));
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + table::row_height(ui.ctx()) > scroll.offset.y + view {
        scroll.offset.y = top + table::row_height(ui.ctx()) - view;
    }
    scroll.store(ui.ctx(), id);
}
