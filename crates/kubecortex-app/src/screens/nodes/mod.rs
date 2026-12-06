//! The Nodes screen (`SCREENS.nodes` in `design/mock/index.html`): the freshness line, a filter,
//! the table with a status pill, the pods figure and a Cordon or Uncordon button per row, and the
//! detail panel for the selected row. The app's content slot draws the header (breadcrumb, title,
//! scope chips) and then calls [`show`]; the screen starts at the freshness line.
//!
//! - Every figure and word comes from the row or the engine (rule C5): readiness and pressures
//!   are `kubecortex-core`'s, the pods per node is `Api::pods_per_node`, which is `Unsupported` when the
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
use super::metrics::object_tab::{ObjectMetricsTab, ObjectTab, Open, Subject};
use super::side_pane::{self, Pane};
use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name};
use crate::shell::{ContentCtx, FilterSpec};
use egui::{Id, Ui};
use kubecortex_core::{ContextId, NodeRow, ObjectRef, ResourceKind};
use words::{PodCounts, Usage};

/// A node, named by where it lives. The context is part of it: a name in another context is
/// another object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RowKey {
    pub(super) context: ContextId,
    pub(super) name: String,
}

impl RowKey {
    pub(super) fn object(&self) -> ObjectRef {
        ObjectRef {
            context: self.context.clone(),
            namespace: None,
            kind: ResourceKind::Node,
            name: self.name.clone(),
        }
    }
}

/// What the Nodes screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    sort: Sort,
    selected: Option<RowKey>,
    /// The node whose detail panel is open.
    pane: Pane<RowKey>,
    /// Net Up and Down presses since the list was last drawn.
    step: i32,
    /// Enter was pressed: open the selected row's detail.
    open: bool,
    /// Esc was pressed: close the detail.
    close_detail: bool,
    /// Overview or Metrics in the detail (Wave 17).
    tab: ObjectTab,
    /// The detail's Metrics tab.
    metrics: ObjectMetricsTab,
}

impl State {
    /// Shows `object` as the whole page (a tab of its own).
    pub(super) fn expand(&mut self, object: &ObjectRef) {
        self.selected = Some(RowKey {
            context: object.context.clone(),
            name: object.name.clone(),
        });
        if let Some(key) = self.selected.clone() {
            self.pane.expand(key);
        }
    }

    /// The object that is the whole page, if one is.
    pub(super) fn expanded(&self) -> Option<ObjectRef> {
        let key = self.pane.key().filter(|_| self.pane.is_expanded());
        key.map(RowKey::object)
    }

    /// Closes the pane.
    pub(super) fn close_pane(&mut self) {
        self.pane.close();
    }

    /// The selected row as an object, for Edit YAML.
    pub(crate) fn selected_object(&self) -> Option<ObjectRef> {
        self.selected.as_ref().map(RowKey::object)
    }

    /// Takes a key of this list's keymap scope. The list applies it when it is drawn, where the
    /// rows as shown are known.
    pub(crate) fn key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action;
        // The list is not drawn behind an expanded pane, so only Esc means anything.
        if self.pane.is_expanded() && !matches!(key, Action::CloseDetail) {
            return;
        }
        match key {
            Action::Up => self.step -= 1,
            Action::Down => self.step += 1,
            Action::Open => self.open = true,
            Action::CloseDetail => self.close_detail = true,
            // The list filter in the header takes `/` (`crate::shell::request_filter_focus`).
            Action::FocusFilter
            | Action::OpenPalette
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
}

impl Default for State {
    fn default() -> Self {
        Self {
            sort: Sort {
                column: list::NAME,
                descending: false,
            },
            selected: None,
            pane: Pane::default(),
            step: 0,
            open: false,
            close_detail: false,
            tab: ObjectTab::Overview,
            metrics: ObjectMetricsTab::default(),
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
        Body::Connecting => states::loading(
            ui,
            theme,
            ("nodes", context_name(ctx)),
            &list::COLUMNS,
            feeds.nodes.started,
        ),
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
            // An object's own page says what became of it, also when the list has no row.
            if rows.is_empty() && !state.pane.is_expanded() {
                if missing.is_some() {
                    states::empty_but_partial(ui, theme, "nodes");
                } else {
                    // Nodes are cluster-scoped: the namespace scope does not narrow them.
                    states::empty(ui, theme, "nodes", "this cluster", live);
                }
            } else {
                let counts = PodCounts::from_feeds(feeds, ctx.view.scope);
                let usage = Usage::from_feeds(feeds, rows);
                body(ui, ctx, state, rows, (&counts, &usage), feeds.api, out);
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
    state.pane.close_if(|key| Some(&key.context) != current);
}

/// The filter and table on the left and, when a row is open, the side pane on the right.
fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[NodeRow],
    figures: (&PodCounts, &Usage),
    api: &kubecortex_api::Api,
    out: &mut Vec<Request>,
) {
    let counts = figures.0;
    // Esc steps the pane back whatever else is on screen, including a list narrowed to nothing.
    if std::mem::take(&mut state.close_detail) {
        state.pane.escape();
    }
    let Some(key) = state.pane.key().cloned() else {
        // The mock clears the selection with the pane (design/mock/NOTES.md, Object side pane).
        state.selected = None;
        list_pane(ui, ctx, state, rows, (figures, false), out);
        return;
    };
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| {
        list_pane(ui, ctx, state, rows, (figures, true), out);
    });
    let event = split.pane_ui(ui, &theme, ("Node", "Close node"), |ui| {
        let row = rows.iter().find(|r| r.name == key.name);
        let metrics = |ui: &mut Ui| {
            let open = Open {
                api,
                target: ObjectRef {
                    context: key.context.clone(),
                    namespace: None,
                    kind: ResourceKind::Node,
                    name: key.name.clone(),
                },
                subject: Subject::Node,
                started: Subject::Node.started(row.and_then(|r| r.created)),
                pods_now: counts.of(&key.name).map(|n| {
                    row.and_then(|r| r.allocatable_pods)
                        .map_or_else(|| n.to_string(), |of| format!("{n} of {of}"))
                }),
            };
            state.metrics.show_in(ui, ctx, open, out);
        };
        match detail::show(ui, ctx, &key, row, counts, (&mut state.tab, metrics), api) {
            Some(detail::Event::Close) => state.pane.close(),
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
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[NodeRow],
    ((counts, usage), narrowed): ((&PodCounts, &Usage), bool),
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let by_namespace = false;
    let shown = list::visible(rows, ctx.filter(), state.sort, (counts, usage));
    ctx.filter_field(
        ui,
        &FilterSpec {
            noun: "nodes",
            shown: shown.len(),
            total: rows.len(),
            by_namespace,
            hint: None,
            to_rows: false,
        },
    );
    if shown.is_empty() {
        // Nothing to move over or open: the keys do not wait for rows that may come later.
        state.step = 0;
        state.open = false;
        let miss = states::Miss {
            nouns: ("node", "nodes"),
            filter: ctx.filter().trim(),
            total: rows.len(),
            scope: None,
        };
        if states::list_no_match(ui, &theme, &miss) {
            ctx.clear_filter();
        }
        return;
    }
    keys(ui, state, &shown, ctx);
    let picked = list::show(ui, ctx, state, &shown, (counts, usage), narrowed);
    if let Some(column) = picked.sort.filter(|c| list::sortable(*c)) {
        state.sort = state.sort.clicked(column);
    }
    if let Some(key) = picked.clicked {
        // A single click selects the row and opens its pane.
        state.selected = Some(key.clone());
        state.pane.select(key);
        side_pane::picked(ui.ctx());
    }
    if let Some(key) = picked.opened {
        state.pane.expand(key);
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
        // The pane follows the selection.
        if let Some(key) = state.selected.clone() {
            state.pane.select(key);
        }
        scroll_to(ui, target);
    }
    if enter && let Some(selected) = state.selected.clone() {
        state.pane.expand(selected);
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
