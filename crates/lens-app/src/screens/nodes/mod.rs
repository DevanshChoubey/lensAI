//! The Nodes screen (`SCREENS.nodes` in `design/mock/index.html`): the freshness line, a filter,
//! the table with a status pill, the pods figure and a Cordon or Uncordon button per row, and the
//! detail panel for the selected row. The app's content slot draws the header (breadcrumb, title,
//! scope chips) and then calls [`show`]; the screen starts at the freshness line.
//!
//! - Every figure and word comes from the row or the engine (rule C5): readiness and pressures
//!   are `lens-core`'s, the pods per node is `Api::pods_per_node`, which is `Unsupported` when the
//!   pods list covers one namespace. The screen then says "n/a" and why, never a guessed count.
//! - The screen never changes the cluster. Cordon, Uncordon and Drain become a
//!   [`Request::Confirm`]; the app opens the confirmation, which shows the server's dry run before
//!   anything runs (rule A4).
//! - A selection and an open detail belong to the context they were made in. They are dropped
//!   when another context is open, and the panel looks its row up in the live list every frame,
//!   so a deleted node is said to be gone instead of drawn from memory (rule A1).
//! - Keys: Up and Down move the selection, Enter opens the detail, Esc closes it and `/` goes to
//!   the filter. They are the keymap's `Scope::Nodes` ([`crate::keymap`]): the app takes them
//!   and hands them to [`State::key`], and the list applies them when it is drawn. They stay
//!   quiet under a dialog, the palette or while the filter box has the keyboard.

mod detail;
mod list;
mod words;

#[cfg(test)]
mod tests;
use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name, search_box};
use crate::shell::ContentCtx;
use egui::{Id, Rect, Stroke, Ui, UiBuilder};
use lens_core::{ContextId, NodeRow, ObjectRef, ResourceKind};
use words::{PodCounts, Usage};

/// Width of the detail panel (`.split{grid-template-columns:minmax(0,1fr) 380px}`).
const DETAIL_WIDTH: f32 = 380.0;
/// Below this width the panel would leave the table too little room: it takes the whole width
/// instead, and the table is behind it until the panel is closed.
const NARROWEST_SPLIT: f32 = 760.0;

/// A node, named by where it lives. The context is part of it: a name in another context is
/// another object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RowKey {
    pub(super) context: ContextId,
    pub(super) name: String,
}

/// What the Nodes screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    sort: Sort,
    filter: String,
    selected: Option<RowKey>,
    /// The node whose detail panel is open.
    detail: Option<RowKey>,
    /// The `/` key was pressed: put the cursor in the filter box.
    focus_filter: bool,
    /// Net Up and Down presses since the list was last drawn.
    step: i32,
    /// Enter was pressed: open the selected row's detail.
    open: bool,
    /// Esc was pressed: close the detail.
    close_detail: bool,
}

impl State {
    /// The selected row as an object, for Edit YAML.
    pub(crate) fn selected_object(&self) -> Option<ObjectRef> {
        self.selected.as_ref().map(|key| ObjectRef {
            context: key.context.clone(),
            namespace: None,
            kind: ResourceKind::Node,
            name: key.name.clone(),
        })
    }

    /// Takes a key of this list's keymap scope. The list applies it when it is drawn, where the
    /// rows as shown are known.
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

/// Draws the Nodes screen's body: the freshness line, then the list or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    forget_other_contexts(ctx, state);
    ctx.list_freshness_line(
        ui,
        feeds.nodes.result,
        ("node", "nodes"),
        feeds.nodes.started,
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    match states::classify(feeds.nodes.result) {
        Body::Connecting => states::connecting(ui, theme, "nodes", context_name(ctx)),
        Body::Forbidden(error) => {
            states::forbidden(ui, theme, "nodes", context_name(ctx), "this cluster", error);
        }
        Body::Failed(error) => states::failed(ui, theme, "nodes", context_name(ctx), error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "nodes", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "nodes", missing);
            }
            if rows.is_empty() {
                if missing.is_some() {
                    states::empty_but_partial(ui, theme, "nodes");
                } else {
                    // Nodes are cluster-scoped: the namespace scope does not narrow them.
                    states::empty(ui, theme, "nodes", "this cluster", live);
                }
            } else {
                let counts = PodCounts::from_feeds(feeds, ctx.view.scope);
                let usage = Usage::from_feeds(feeds, rows);
                body(ui, ctx, state, rows, (&counts, &usage), out);
            }
        }
    }
}

/// A selection or detail made in another context is dropped: a name in one context says nothing
/// about another.
fn forget_other_contexts(ctx: &ContentCtx<'_>, state: &mut State) {
    let current = ctx.view.current;
    let is_stale = |key: &Option<RowKey>| {
        key.as_ref()
            .is_some_and(|key| Some(&key.context) != current)
    };
    if is_stale(&state.selected) {
        state.selected = None;
    }
    if is_stale(&state.detail) {
        state.detail = None;
    }
}

/// The filter and table on the left and, when a detail is open, the panel on the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[NodeRow],
    figures: (&PodCounts, &Usage),
    out: &mut Vec<Request>,
) {
    let counts = figures.0;
    let full = ui.available_rect_before_wrap();
    // Esc closes the detail whatever else is on screen, including a list narrowed to nothing.
    if std::mem::take(&mut state.close_detail) {
        state.detail = None;
    }
    let Some(key) = state.detail.clone() else {
        list_pane(ui, ctx, state, rows, figures, out);
        return;
    };
    let width = if full.width() < NARROWEST_SPLIT {
        full.width()
    } else {
        DETAIL_WIDTH
    };
    let panel = Rect::from_min_max(egui::pos2(full.right() - width, full.top()), full.max);
    if width < full.width() {
        let left = Rect::from_min_max(full.min, egui::pos2(panel.left(), full.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            list_pane(ui, ctx, state, rows, figures, out);
        });
    }
    let p = ctx.theme.palette;
    ui.painter().rect_filled(panel, 0.0, p.sheet);
    ui.painter()
        .vline(panel.left(), panel.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        let row = rows.iter().find(|r| r.name == key.name);
        match detail::show(ui, ctx, &key, row, counts) {
            Some(detail::Event::Close) => state.detail = None,
            Some(detail::Event::Confirm(action, target)) => {
                out.push(Request::Confirm { action, target });
            }
            Some(detail::Event::Edit(target)) => out.push(Request::Edit(target)),
            Some(detail::Event::Shell(target)) => {
                out.push(Request::Terminal(
                    crate::screens::TerminalRequest::NodeShell(target),
                ));
            }
            None => {}
        }
    });
}

fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[NodeRow],
    (counts, usage): (&PodCounts, &Usage),
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let filter = search_box(ui, &theme, &mut state.filter, "Filter by name");
    if std::mem::take(&mut state.focus_filter) {
        filter.request_focus();
    }
    ui.add_space(12.0);
    let shown = list::visible(rows, &state.filter, state.sort, (counts, usage));
    if shown.is_empty() {
        // Nothing to move over or open: the keys do not wait for rows that may come later.
        state.step = 0;
        state.open = false;
        states::no_match(ui, &theme, "nodes", state.filter.trim());
        return;
    }
    keys(ui, state, &shown, ctx);
    let picked = list::show(ui, ctx, state, &shown, counts, usage);
    if let Some(column) = picked.sort.filter(|c| list::sortable(*c)) {
        state.sort = state.sort.clicked(column);
    }
    if let Some(key) = picked.clicked {
        state.selected = Some(key);
    }
    if let Some(key) = picked.opened {
        state.detail = Some(key);
    }
    if let Some((action, target)) = picked.action {
        out.push(Request::Confirm { action, target });
    }
}

/// Applies the keys the keymap handed over ([`State::key`]) to the list as shown.
fn keys(ui: &mut Ui, state: &mut State, shown: &[&NodeRow], ctx: &ContentCtx<'_>) {
    let step = i64::from(std::mem::take(&mut state.step));
    let enter = std::mem::take(&mut state.open);
    let Some(current) = ctx.view.current else {
        return;
    };
    let key_at = |index: usize| {
        shown.get(index).map(|r| RowKey {
            context: current.clone(),
            name: r.name.clone(),
        })
    };
    if step != 0 {
        let position = state
            .selected
            .as_ref()
            .and_then(|s| shown.iter().position(|r| r.name == s.name));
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
        state.selected = key_at(target);
        scroll_to(ui, target);
    }
    if enter && let Some(selected) = state.selected.clone() {
        state.detail = Some(selected);
    }
}

/// Scrolls the table so row `index` is in view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn scroll_to(ui: &Ui, index: usize) {
    let id = ui.make_persistent_id(Id::new("nodes-table"));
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
