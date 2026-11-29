//! The Deployments screen (`SCREENS.deployments` in `design/mock/index.html`): the freshness
//! line, a filter, the table with a rollout pill and a Scale and a Restart button per row, and
//! the detail panel for the selected row. The app's content slot draws the header (breadcrumb,
//! title, scope chips) and then calls [`show`]; the screen starts at the freshness line.
//!
//! - Every figure and word comes from the row (rule C5): ready, up to date, available and the
//!   rollout state are `lens-api`'s, the screen colours and sorts them.
//! - The screen never changes the cluster. Scale and Restart become a
//!   [`Request::Confirm`]; the app opens the confirmation, which shows the server's dry run
//!   before anything runs (rule A4).
//! - A selection and an open detail belong to the context they were made in. They are dropped
//!   when another context is open, and the panel looks its row up in the live list every frame,
//!   so a deleted deployment is said to be gone instead of drawn from memory (rule A1).
//! - Keys: Up and Down move the selection, Enter opens the detail, Esc closes it and `/` goes to
//!   the filter. They work while the list has the keyboard focus (a click on a row gives it), so
//!   they stay quiet under a dialog, the palette or the filter box. The keymap has no Deployments
//!   scope yet (`docs/interface-requests.md`).

mod detail;
mod list;
mod words;

#[cfg(test)]
mod tests;
use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name, scope_words, search_box};
use crate::shell::ContentCtx;
use egui::{EventFilter, Id, Key, Modifiers, Rect, Sense, Stroke, Ui, UiBuilder};
use lens_core::{ContextId, DeploymentRow, NamespaceScope};

/// Width of the detail panel (`.split{grid-template-columns:minmax(0,1fr) 380px}`).
const DETAIL_WIDTH: f32 = 380.0;
/// Below this width the panel would leave the table too little room: it takes the whole width
/// instead, and the table is behind it until the panel is closed.
const NARROWEST_SPLIT: f32 = 760.0;

/// A deployment, named by where it lives. The context is part of it: a name in another context is
/// another object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RowKey {
    pub(super) context: ContextId,
    pub(super) namespace: String,
    pub(super) name: String,
}

/// What the Deployments screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    sort: Sort,
    filter: String,
    selected: Option<RowKey>,
    /// The deployment whose detail panel is open.
    detail: Option<RowKey>,
    /// The `/` key was pressed: put the cursor in the filter box.
    focus_filter: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: Sort {
                column: list::NAMESPACE,
                descending: false,
            },
            filter: String::new(),
            selected: None,
            detail: None,
            focus_filter: false,
        }
    }
}

/// Draws the Deployments screen's body: the freshness line, then the list or the state it is in.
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
        feeds.deployments.result,
        ("deployment", "deployments"),
        feeds.deployments.started,
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let scope = scope_words(ctx.view.scope).to_owned();
    let scope = scope.as_str();
    match states::classify(feeds.deployments.result) {
        Body::Connecting => states::connecting(ui, theme, "deployments", context_name(ctx)),
        Body::Forbidden(error) => {
            states::forbidden(ui, theme, "deployments", context_name(ctx), scope, error);
        }
        Body::Failed(error) => states::failed(ui, theme, "deployments", context_name(ctx), error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "deployments", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "deployments", missing);
            }
            if rows.is_empty() {
                if missing.is_some() {
                    states::empty_but_partial(ui, theme, "deployments");
                } else {
                    states::empty(ui, theme, "deployments", scope, live);
                }
            } else {
                body(ui, ctx, state, rows, out);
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
    rows: &[DeploymentRow],
    out: &mut Vec<Request>,
) {
    let full = ui.available_rect_before_wrap();
    let Some(key) = state.detail.clone() else {
        list_pane(ui, ctx, state, rows, out);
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
            list_pane(ui, ctx, state, rows, out);
        });
    }
    let p = ctx.theme.palette;
    ui.painter().rect_filled(panel, 0.0, p.sheet);
    ui.painter()
        .vline(panel.left(), panel.y_range(), Stroke::new(1.0, p.line));
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        let row = rows
            .iter()
            .find(|r| r.namespace == key.namespace && r.name == key.name);
        match detail::show(ui, ctx, &key, row) {
            Some(detail::Event::Close) => state.detail = None,
            Some(detail::Event::Confirm(action, target)) => {
                out.push(Request::Confirm { action, target });
            }
            None => {}
        }
    });
}

fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[DeploymentRow],
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let filter = search_box(ui, &theme, &mut state.filter, "Filter by name");
    if std::mem::take(&mut state.focus_filter) {
        filter.request_focus();
    }
    ui.add_space(12.0);
    let shown = list::visible(rows, &state.filter, state.sort);
    if shown.is_empty() {
        states::no_match(ui, &theme, "deployments", state.filter.trim());
        return;
    }
    let list_id = Id::new("deployments-list");
    let region = ui.available_rect_before_wrap();
    ui.interact(region, list_id, Sense::focusable_noninteractive());
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            list_id,
            EventFilter {
                vertical_arrows: true,
                escape: true,
                ..EventFilter::default()
            },
        );
    });
    if ui.memory(|m| m.has_focus(list_id)) {
        keys(ui, state, &shown, ctx);
    }
    let picked = list::show(ui, ctx, state, &shown);
    if let Some(column) = picked.sort {
        state.sort = state.sort.clicked(column);
    }
    if let Some(key) = picked.clicked {
        state.selected = Some(key);
        ui.memory_mut(|m| m.request_focus(list_id));
    }
    if let Some(key) = picked.opened {
        state.detail = Some(key);
    }
    if let Some(namespace) = picked.scope {
        ctx.set_scope(NamespaceScope::One(namespace));
    }
    if let Some((action, target)) = picked.action {
        out.push(Request::Confirm { action, target });
    }
}

/// Up, Down, Enter, Esc and `/` while the list has the focus.
fn keys(ui: &mut Ui, state: &mut State, shown: &[&DeploymentRow], ctx: &ContentCtx<'_>) {
    let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let step = i64::from(pressed(Key::ArrowDown)) - i64::from(pressed(Key::ArrowUp));
    let enter = pressed(Key::Enter);
    let escape = pressed(Key::Escape);
    let slash = pressed(Key::Slash);
    let Some(current) = ctx.view.current else {
        return;
    };
    let key_at = |index: usize| {
        shown.get(index).map(|r| RowKey {
            context: current.clone(),
            namespace: r.namespace.clone(),
            name: r.name.clone(),
        })
    };
    if step != 0 {
        let position = state.selected.as_ref().and_then(|s| {
            shown
                .iter()
                .position(|r| r.namespace == s.namespace && r.name == s.name)
        });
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
    if escape {
        state.detail = None;
    }
    if slash {
        state.focus_filter = true;
    }
}

/// Scrolls the table so row `index` is in view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn scroll_to(ui: &Ui, index: usize) {
    let id = ui.make_persistent_id(Id::new("deployments-table"));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let top = table::ROW_HEIGHT * f32::from(u16::try_from(index).unwrap_or(u16::MAX));
    let view = (ui.available_height() - table::HEADER_HEIGHT).max(table::ROW_HEIGHT);
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + table::ROW_HEIGHT > scroll.offset.y + view {
        scroll.offset.y = top + table::ROW_HEIGHT - view;
    }
    scroll.store(ui.ctx(), id);
}
