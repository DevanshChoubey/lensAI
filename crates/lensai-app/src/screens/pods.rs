//! The Pods screen (`SCREENS.pods` in `design/mock/index.html`): name, namespace (when the scope
//! is All), status pill, ready, restarts, node, age. The status word is the backend's
//! (`PodRow.status`); the screen only colours it (rule C5).

use super::pill::{pill, pod_tone};
use super::side_pane::{self, Mode};
use super::states::{self, Body};
use super::table::{self, Column, Sort, TableSpec};
use super::{context_name, link_cell, scope_words, text_cell, text_cell_response};
use crate::shell::{ContentCtx, FilterSpec};
use crate::theme;
use egui::{RichText, Ui};
use lensai_core::{NamespaceScope, PodRow, QueryResult, age_since};
use std::cmp::{Ordering, Reverse};
use std::time::SystemTime;

mod bulk;

const CHECK: usize = 0;
const NAME: usize = 1;
const NAMESPACE: usize = 2;
const STATUS: usize = 3;
const READY: usize = 4;
const RESTARTS: usize = 5;
const NODE: usize = 6;
const AGE: usize = 7;

/// The room both buttons need, right-aligned on their row.
const TOOLBAR_ROOM: f32 = 640.0;

/// The checkbox column's width: the box and the cell padding either side.
const CHECK_WIDTH: f32 = 38.0;

/// More restarts than this are drawn in the failing colour (the mock's `p.rs>5`).
const MANY_RESTARTS: u32 = 5;

const fn column(title: &'static str, width: Option<f32>, right: bool, optional: bool) -> Column {
    Column {
        title,
        width,
        min_width: 220.0,
        right,
        enabled: true,
        optional,
    }
}

const COLUMNS: [Column; 8] = [
    column("", Some(CHECK_WIDTH), false, false),
    column("Name", None, false, false),
    column("Namespace", Some(150.0), false, false),
    column("Status", Some(170.0), false, false),
    column("Ready", Some(70.0), true, false),
    column("Restarts", Some(84.0), true, false),
    column("Node", Some(230.0), false, true),
    column("Age", Some(76.0), true, true),
];

/// What the screen remembers.
#[derive(Debug, Clone)]
pub(super) struct PodsState {
    pub(super) sort: Sort,
    /// The selected pod: (namespace, name).
    pub(super) selected: Option<(String, String)>,
    /// A pod the user asked to open this frame (a click, an arrow key, Enter); the app takes it
    /// and does nothing when that pod's detail is already shown.
    pub(super) open: Option<(String, String)>,
    /// Whether the open pod's detail is beside the list or expanded over it ([`side_pane`]).
    /// Meaningful while the app has a detail open; the app resets it when it has none.
    pub(super) mode: Mode,
    /// Rows to move the selection by, from the arrow keys since the list was last drawn.
    pub(super) step: i32,
    /// The checkbox column, the Columns popover and the Delete selected queue.
    pub(super) bulk: bulk::Bulk,
}

impl Default for PodsState {
    fn default() -> Self {
        Self {
            sort: Sort {
                column: NAMESPACE,
                descending: false,
            },
            selected: None,
            open: None,
            mode: Mode::Open,
            step: 0,
            bulk: bulk::Bulk::default(),
        }
    }
}

/// Orders by the sorted column, then by namespace, then by name (rule A7: a stable tie-break,
/// the same whichever way the column runs).
fn compare(a: &PodRow, b: &PodRow, sort: Sort) -> Ordering {
    let primary = match sort.column {
        NAME => a.name.cmp(&b.name),
        STATUS => a.status.cmp(&b.status),
        READY => (a.ready.ready, a.ready.total).cmp(&(b.ready.ready, b.ready.total)),
        RESTARTS => a.restarts.cmp(&b.restarts),
        NODE => a.node.cmp(&b.node),
        // Ascending age is youngest first, so the creation time runs backwards.
        AGE => Reverse(a.created).cmp(&Reverse(b.created)),
        _ => a.namespace.cmp(&b.namespace),
    };
    let primary = if sort.descending {
        primary.reverse()
    } else {
        primary
    };
    primary
        .then_with(|| a.namespace.cmp(&b.namespace))
        .then_with(|| a.name.cmp(&b.name))
}

/// A node's name for the list: the first DNS label (`ip-10-4-1-21` for
/// `ip-10-4-1-21.example.internal`), as the mock shows it. An IP address is kept whole. Display
/// only; the full name is in the tooltip.
pub(super) fn short_node(node: &str) -> &str {
    if node.parse::<std::net::IpAddr>().is_ok() {
        return node;
    }
    node.split('.').next().unwrap_or(node)
}

/// Rows whose name contains `filter`, ignoring case, in display order. When the list spans
/// namespaces (`by_namespace`) the namespace is matched too (the mock's `lfMatch`).
fn visible<'a>(
    rows: &'a [PodRow],
    (filter, by_namespace): (&str, bool),
    sort: Sort,
) -> Vec<&'a PodRow> {
    let needle = filter.trim().to_lowercase();
    let mut shown: Vec<&PodRow> = rows
        .iter()
        .filter(|r| {
            needle.is_empty()
                || r.name.to_lowercase().contains(&needle)
                || (by_namespace && r.namespace.to_lowercase().contains(&needle))
        })
        .collect();
    shown.sort_by(|a, b| compare(a, b, sort));
    shown
}

pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut PodsState,
    result: Option<&QueryResult<Vec<PodRow>>>,
    connecting_since: Option<SystemTime>,
    narrowed: bool,
) {
    ctx.list_freshness_line(ui, result, ("pod", "pods"), connecting_since);
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let scope = scope_words(ctx.view.scope).to_owned();
    let scope = scope.as_str();
    match states::classify(result) {
        Body::Connecting => {
            let mut columns = COLUMNS;
            if let Some(namespace) = columns.get_mut(NAMESPACE) {
                namespace.enabled = matches!(ctx.view.scope, NamespaceScope::All);
            }
            if narrowed {
                table::drop_optional(&mut columns);
            }
            states::loading(
                ui,
                theme,
                ("pods", context_name(ctx)),
                &columns,
                connecting_since,
            );
        }
        Body::Forbidden(error) => {
            states::forbidden(ui, theme, "pods", context_name(ctx), scope, error);
        }
        Body::Failed(error) => states::failed(ui, theme, "pods", context_name(ctx), error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "pods", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            let by_namespace = matches!(ctx.view.scope, NamespaceScope::All);
            let shown = visible(rows, (ctx.filter(), by_namespace), state.sort).len();
            ctx.filter_field(
                ui,
                &FilterSpec {
                    noun: "pods",
                    shown,
                    total: rows.len(),
                    by_namespace,
                    hint: None,
                    to_rows: false,
                },
            );
            if !rows.is_empty() {
                // Beside an open pane the list is narrow: the buttons go to the left.
                let wide = ui.available_width() > TOOLBAR_ROOM;
                ui.horizontal(|ui| bulk::toolbar(ui, theme, &mut state.bulk, wide));
                if let Some(reason) = state.bulk.refused() {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Delete selected: {reason}"))
                                .size(12.0)
                                .color(theme.palette.ink_3),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(12.0);
            }
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "pods", missing);
            }
            if rows.is_empty() {
                if missing.is_some() {
                    states::empty_but_partial(ui, theme, "pods");
                } else {
                    states::empty(ui, theme, "pods", scope, live);
                }
            } else {
                list(ui, ctx, state, rows, narrowed);
            }
        }
    }
}

/// The filter hid every pod: say so, and offer to clear it.
fn no_match(ui: &mut Ui, ctx: &mut ContentCtx<'_>, total: usize) {
    let theme = ctx.theme;
    let miss = states::Miss {
        nouns: ("pod", "pods"),
        filter: ctx.filter().trim(),
        total,
        scope: Some(ctx.view.scope),
    };
    if states::list_no_match(ui, &theme, &miss) {
        ctx.clear_filter();
    }
}

fn list(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut PodsState,
    rows: &[PodRow],
    narrowed: bool,
) {
    let by_namespace = matches!(ctx.view.scope, NamespaceScope::All);
    let shown = visible(rows, (ctx.filter(), by_namespace), state.sort);
    if shown.is_empty() {
        no_match(ui, ctx, rows.len());
        return;
    }
    let mut columns = COLUMNS;
    if let Some(namespace) = columns.get_mut(NAMESPACE) {
        namespace.enabled = matches!(ctx.view.scope, NamespaceScope::All);
    }
    for index in &state.bulk.hidden {
        if let Some(column) = columns.get_mut(*index) {
            column.enabled = false;
        }
    }
    if narrowed {
        table::drop_optional(&mut columns);
    }
    state.bulk.retain_existing(
        rows.iter()
            .map(|r| (r.namespace.clone(), r.name.clone()))
            .collect::<Vec<_>>()
            .iter(),
    );
    let keys: Vec<bulk::PodKey> = shown
        .iter()
        .map(|r| (r.namespace.clone(), r.name.clone()))
        .collect();
    // The select-all box sits in the header's first cell, drawn over it after the table.
    let header_cell = egui::Rect::from_min_size(
        ui.cursor().min,
        egui::vec2(CHECK_WIDTH, table::HEADER_HEIGHT),
    );
    if state.step != 0 {
        step_selection(ui, state, &shown);
    }
    let spec = TableSpec {
        id: "pods-table",
        columns: &columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let selected = state.selected.clone();
    let mut scope_pick = None;
    let events = table::show(
        ui,
        &ctx.theme,
        &spec,
        &|row| {
            shown.get(row).is_some_and(|r| {
                selected
                    .as_ref()
                    .is_some_and(|(ns, name)| *ns == r.namespace && *name == r.name)
            })
        },
        &mut |ui, row, col| {
            if let Some(pod) = shown.get(row) {
                if col == CHECK {
                    check_cell(ui, &mut state.bulk, pod);
                } else {
                    cell(ui, ctx, pod, col, &mut scope_pick);
                }
            }
        },
    );
    select_all(ui, header_cell, &mut state.bulk, &keys);
    if let Some(namespace) = scope_pick {
        ctx.set_scope(NamespaceScope::One(namespace));
    }
    if let Some(column) = events.header_clicked {
        state.sort = state.sort.clicked(column);
    }
    apply_row_events(ui, state, &shown, &events);
}

/// A click on a row selects the pod and opens its pane; a double click expands it.
fn apply_row_events(
    ui: &Ui,
    state: &mut PodsState,
    shown: &[&PodRow],
    events: &table::TableEvents,
) {
    if let Some(row) = events.row_clicked
        && let Some(pod) = shown.get(row)
    {
        // `picked` records the click for a double click whose second click lands on the pane.
        state.selected = Some((pod.namespace.clone(), pod.name.clone()));
        state.open.clone_from(&state.selected);
        side_pane::picked(ui.ctx());
    }
    if events.row_double_clicked.is_some() {
        state.open.clone_from(&state.selected);
        state.mode = Mode::Expanded;
    }
}

/// Moves the selection by the arrow keys' net steps over the rows as shown, stopping at the first
/// and the last (the mock's `ArrowUp` and `ArrowDown`). With nothing selected the first row is
/// chosen. Scrolls the table so the row is in view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn step_selection(ui: &Ui, state: &mut PodsState, shown: &[&PodRow]) {
    let step = std::mem::take(&mut state.step);
    let current = state.selected.as_ref().and_then(|(ns, name)| {
        shown
            .iter()
            .position(|r| r.namespace == *ns && r.name == *name)
    });
    let last = shown.len().saturating_sub(1);
    let target = match current {
        None => 0,
        Some(index) => {
            let moved = i64::try_from(index)
                .unwrap_or(i64::MAX)
                .saturating_add(i64::from(step));
            usize::try_from(moved.max(0)).unwrap_or(0).min(last)
        }
    };
    let Some(pod) = shown.get(target) else {
        return;
    };
    state.selected = Some((pod.namespace.clone(), pod.name.clone()));
    // The pane follows the selection.
    state.open.clone_from(&state.selected);
    // The table's scroll area is keyed by its id under this ui; keep the row inside it.
    let id = ui.make_persistent_id(egui::Id::new("pods-table"));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let top = table::row_height(ui.ctx()) * f32::from(u16::try_from(target).unwrap_or(u16::MAX));
    let view = (ui.available_height() - table::HEADER_HEIGHT).max(table::row_height(ui.ctx()));
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + table::row_height(ui.ctx()) > scroll.offset.y + view {
        scroll.offset.y = top + table::row_height(ui.ctx()) - view;
    }
    scroll.store(ui.ctx(), id);
}

/// The tick box of one row. A click on it is the box's, never a row click.
fn check_cell(ui: &mut Ui, bulk: &mut bulk::Bulk, pod: &PodRow) {
    let key = (pod.namespace.clone(), pod.name.clone());
    let mut on = bulk.ticked.contains(&key);
    let response = ui.add(egui::Checkbox::without_text(&mut on));
    let label = format!("Select {}", pod.name);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &label));
    if response.changed() {
        if on {
            bulk.ticked.insert(key);
        } else {
            bulk.ticked.remove(&key);
        }
    }
}

/// The header's select-all box: ticks every pod as shown, or clears them when all are ticked.
fn select_all(ui: &mut Ui, rect: egui::Rect, bulk: &mut bulk::Bulk, shown: &[bulk::PodKey]) {
    let mut all = !shown.is_empty() && shown.iter().all(|k| bulk.ticked.contains(k));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(10.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let response = child.add(egui::Checkbox::without_text(&mut all));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, all, "Select all")
    });
    if response.changed() {
        bulk.toggle_all(shown);
    }
}

/// One cell of a visible row.
fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    pod: &PodRow,
    col: usize,
    scope_pick: &mut Option<String>,
) {
    let p = ctx.theme.palette;
    match col {
        NAME => text_cell(ui, RichText::new(&pod.name).color(p.ink)),
        NAMESPACE => {
            if link_cell(ui, &ctx.theme, &pod.namespace) {
                *scope_pick = Some(pod.namespace.clone());
            }
        }
        STATUS => {
            pill(ui, &p, pod_tone(&pod.phase, &pod.status), &pod.status);
        }
        READY => text_cell(
            ui,
            RichText::new(format!("{}/{}", pod.ready.ready, pod.ready.total)).color(p.ink),
        ),
        RESTARTS => {
            let text = RichText::new(pod.restarts.to_string());
            text_cell(
                ui,
                if pod.restarts > MANY_RESTARTS {
                    text.font(theme::semibold_font(13.0)).color(p.bad)
                } else {
                    text.color(p.ink_3)
                },
            );
        }
        NODE => match pod.node.as_deref() {
            Some(node) => {
                text_cell_response(ui, RichText::new(short_node(node)).color(p.ink_3))
                    .on_hover_text(node);
            }
            None => {
                text_cell(ui, RichText::new("not scheduled").color(p.ink_3));
            }
        },
        AGE => text_cell(
            ui,
            RichText::new(pod.created.map_or_else(
                || "unknown".to_owned(),
                |created| age_since(created, ctx.view.now),
            ))
            .color(p.ink_3),
        ),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::short_node;

    // provenance: derived from the mock's nodeName (first label of the node's DNS name); an IP
    // address has no labels to drop.
    #[test]
    fn a_node_name_is_cut_at_the_first_dot_unless_it_is_an_address() {
        assert_eq!(short_node("ip-10-4-1-21.example.internal"), "ip-10-4-1-21");
        assert_eq!(short_node("kind-control-plane"), "kind-control-plane");
        assert_eq!(short_node("10.0.0.7"), "10.0.0.7");
    }
}
