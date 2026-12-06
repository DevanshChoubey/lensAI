//! The Namespaces screen (`SCREENS.namespaces` in `design/mock/index.html`): name, phase pill, age.
//!
//! The list keys (W17, `moveSel` and `KEYS.namespaces` in the mock): `↑`/`↓` move the selection
//! over the rows as shown, never the scope; there is no pane, so `Enter` does what a click does and
//! scopes to the selected namespace.

use super::pill::{namespace_label, namespace_tone, pill};
use super::states::{self, Body};
use super::table::{self, Column, Sort, TableSpec};
use super::{context_name, text_cell};
use crate::keymap::Action;
use crate::screens::name_cell::{self, name_cell};
use crate::shell::{ContentCtx, FilterSpec};
use egui::{RichText, Ui};
use kubecortex_core::{NamespaceRow, NamespaceScope, QueryResult, age_since};
use std::cmp::{Ordering, Reverse};
use std::time::SystemTime;

const NAME: usize = 0;
const PHASE: usize = 1;
const AGE: usize = 2;

/// The table's id, for its scroll state.
const TABLE: &str = "namespaces-table";

const COLUMNS: [Column; 3] = [
    Column {
        title: "Name",
        width: None,
        min_width: 200.0,
        right: false,
        enabled: true,
        optional: false,
    },
    Column {
        title: "Status",
        width: Some(160.0),
        min_width: 0.0,
        right: false,
        enabled: true,
        optional: false,
    },
    Column {
        title: "Age",
        width: Some(80.0),
        min_width: 0.0,
        right: true,
        enabled: true,
        optional: false,
    },
];

/// What the screen remembers.
#[derive(Debug, Clone)]
pub(super) struct NamespacesState {
    pub(super) sort: Sort,
    pub(super) selected: Option<String>,
    /// The arrow keys' net steps since the last frame, applied to the rows as shown.
    step: i32,
    /// `Enter` was pressed: scope to the selected namespace.
    open: bool,
}

impl Default for NamespacesState {
    fn default() -> Self {
        Self {
            sort: Sort {
                column: NAME,
                descending: false,
            },
            selected: None,
            step: 0,
            open: false,
        }
    }
}

impl NamespacesState {
    /// Takes a key of the keymap's `Scope::Kinds` (the list keys).
    pub(super) fn key(&mut self, key: Action) {
        match key {
            Action::Up => self.step -= 1,
            Action::Down => self.step += 1,
            Action::Open => self.open = true,
            // `/` goes to the header's filter (`crate::shell::request_filter_focus`); there is no
            // pane for Esc to close.
            Action::FocusFilter
            | Action::CloseDetail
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

/// Orders by the sorted column, then by name (rule A7: a stable tie-break). Namespaces have no
/// namespace, so name is the whole tie-break.
fn compare(a: &NamespaceRow, b: &NamespaceRow, sort: Sort) -> Ordering {
    let primary = match sort.column {
        PHASE => a.phase.cmp(&b.phase),
        // Ascending age is youngest first, so the creation time runs backwards.
        AGE => Reverse(a.created).cmp(&Reverse(b.created)),
        _ => a.name.cmp(&b.name),
    };
    let primary = if sort.descending {
        primary.reverse()
    } else {
        primary
    };
    primary.then_with(|| a.name.cmp(&b.name))
}

pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut NamespacesState,
    result: Option<&QueryResult<Vec<NamespaceRow>>>,
    connecting_since: Option<SystemTime>,
) {
    ctx.list_freshness_line(ui, result, ("namespace", "namespaces"), connecting_since);
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    match states::classify(result) {
        Body::Connecting => states::loading(
            ui,
            theme,
            ("namespaces", context_name(ctx)),
            &COLUMNS,
            connecting_since,
        ),
        Body::Forbidden(error) => {
            states::forbidden(
                ui,
                theme,
                "namespaces",
                context_name(ctx),
                "this cluster",
                error,
            );
        }
        Body::Failed(error) => {
            states::failed(ui, theme, "namespaces", context_name(ctx), error);
        }
        Body::Unsupported(reason) => states::unsupported(ui, theme, "namespaces", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            let shown = matching(rows, ctx.filter()).count();
            ctx.filter_field(
                ui,
                &FilterSpec {
                    noun: "namespaces",
                    shown,
                    total: rows.len(),
                    by_namespace: false,
                    hint: None,
                    to_rows: false,
                },
            );
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "namespaces", missing);
            }
            if rows.is_empty() {
                if missing.is_some() {
                    states::empty_but_partial(ui, theme, "namespaces");
                } else {
                    states::empty(ui, theme, "namespaces", "this cluster", live);
                }
            } else {
                list(ui, ctx, state, rows);
            }
        }
    }
    // Keys pressed while no list was drawn are dropped, never kept for a later list.
    state.step = 0;
    state.open = false;
}

/// The rows whose name contains `filter`, ignoring case.
fn matching<'a>(
    rows: &'a [NamespaceRow],
    filter: &str,
) -> impl Iterator<Item = &'a NamespaceRow> + use<'a> {
    let needle = filter.trim().to_lowercase();
    rows.iter()
        .filter(move |r| needle.is_empty() || r.name.to_lowercase().contains(&needle))
}

/// Applies the keys the keymap handed over ([`NamespacesState::key`]) to the rows as shown.
fn keys(ui: &Ui, ctx: &mut ContentCtx<'_>, state: &mut NamespacesState, shown: &[&NamespaceRow]) {
    let step = std::mem::take(&mut state.step);
    let open = std::mem::take(&mut state.open);
    let at = state
        .selected
        .as_deref()
        .and_then(|s| shown.iter().position(|r| r.name == s));
    if step != 0
        && let Some(target) = super::crds::step_index(at, step, shown.len())
        && let Some(row) = shown.get(target)
    {
        state.selected = Some(row.name.clone());
        table::scroll_row_into_view(ui, TABLE, target);
    }
    // Only a selected row that is shown: the filter may have hidden it.
    if open
        && let Some(name) = state
            .selected
            .as_deref()
            .filter(|s| shown.iter().any(|r| r.name == *s))
    {
        ctx.set_scope(NamespaceScope::One(name.to_owned()));
    }
}

fn list(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut NamespacesState, rows: &[NamespaceRow]) {
    let mut sorted: Vec<&NamespaceRow> = matching(rows, ctx.filter()).collect();
    if sorted.is_empty() {
        let theme = ctx.theme;
        let miss = states::Miss {
            nouns: ("namespace", "namespaces"),
            filter: ctx.filter().trim(),
            total: rows.len(),
            scope: None,
        };
        if states::list_no_match(ui, &theme, &miss) {
            ctx.clear_filter();
        }
        return;
    }
    sorted.sort_by(|a, b| compare(a, b, state.sort));
    keys(ui, ctx, state, &sorted);
    let p = ctx.theme.palette;
    let now = ctx.view.now;
    let spec = TableSpec {
        id: TABLE,
        columns: &COLUMNS,
        sort: state.sort,
        row_count: sorted.len(),
    };
    let selected = state.selected.clone();
    let mut events =
        table::show(
            ui,
            &ctx.theme,
            &spec,
            &|row| {
                sorted
                    .get(row)
                    .is_some_and(|r| selected.as_deref() == Some(r.name.as_str()))
            },
            &mut |ui, row, col| {
                let Some(r) = sorted.get(row) else {
                    return;
                };
                match col {
                    NAME => {
                        let font = name_cell::body(ui);
                        name_cell(ui, &r.name, font, p.ink);
                    }
                    PHASE => {
                        pill(ui, &p, namespace_tone(&r.phase), &namespace_label(&r.phase));
                    }
                    AGE => text_cell(
                        ui,
                        RichText::new(r.created.map_or_else(
                            || "unknown".to_owned(),
                            |created| age_since(created, now),
                        ))
                        .color(p.ink_3),
                    ),
                    _ => {}
                }
            },
        );
    events.namespace_menus(&|row| sorted.get(row).map(|r| r.name.clone()));
    if let Some(column) = events.header_clicked {
        state.sort = state.sort.clicked(column);
    }
    if let Some(row) = events.row_clicked
        && let Some(r) = sorted.get(row)
    {
        state.selected = Some(r.name.clone());
        // A row click scopes to that namespace, as the mock does.
        ctx.set_scope(NamespaceScope::One(r.name.clone()));
    }
}
