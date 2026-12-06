//! The Pods screen (`SCREENS.pods` in `design/mock/index.html`): name, namespace (when the scope
//! is All), status pill, ready, restarts, node, age. The status word is the backend's
//! (`PodRow.status`); the screen only colours it (rule C5).
//!
//! Wave 19: whole columns drop in a fixed order when the table is too wide for its box (U1), a
//! list whose watch dropped is drawn muted (U5), a protected context has no tick column (U10),
//! the empty state names the scope (U23) and a delete that was sent stays struck through until
//! the watch removes the row (U31).

use super::ns_cell::{is_old, namespace_link};
use super::pill::{pill, pod_tone};
use super::side_pane::{self, Mode};
use super::states::{self, Body};
use super::table::{self, Column, Sort, TableSpec};
use super::{context_name, text_cell, text_cell_response};
use crate::screens::name_cell::{self, name_cell};
use crate::shell::{ContentCtx, FilterSpec};
use crate::theme;
use crate::tick::{Mark, tick_bare};
use egui::{RichText, Ui};
use kubecortex_api::PodsUsage;
use kubecortex_core::{
    ContextId, NamespaceScope, ObjectRef, PodRow, QueryResult, ResourceKind, ResultScope, age_since,
};
use std::cmp::{Ordering, Reverse};
use std::sync::Arc;
use std::time::SystemTime;

mod bulk;
mod usage;
mod widths;

const CHECK: usize = 0;
const NAME: usize = 1;
const NAMESPACE: usize = 2;
const STATUS: usize = 3;
const READY: usize = 4;
const RESTARTS: usize = 5;
const CPU: usize = 6;
const MEMORY: usize = 7;
const NODE: usize = 8;
const AGE: usize = 9;

/// The room both buttons need, right-aligned on their row.
const TOOLBAR_ROOM: f32 = 640.0;

/// The checkbox column's width: the box and the cell padding either side.
const CHECK_WIDTH: f32 = 38.0;

/// The least the name keeps beside a pane.
const NAME_BESIDE_PANE: f32 = 160.0;

/// More restarts than this are drawn in the failing colour (the mock's `p.rs>5`).
const MANY_RESTARTS: u32 = 5;

/// The order whole columns drop in when the table is wider than its box (U1: Age, Node, usage
/// bar, Namespace, Memory, CPU, Restarts, Ready, Status). The list has no usage bar, so that step
/// is not here; Name never drops.
const DROP_ORDER: [usize; 8] = [AGE, NODE, NAMESPACE, MEMORY, CPU, RESTARTS, READY, STATUS];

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

const COLUMNS: [Column; 10] = [
    column("", Some(CHECK_WIDTH), false, false),
    column("Name", None, false, false),
    column("Namespace", Some(150.0), false, false),
    column("Status", Some(158.0), false, false),
    column("Ready", Some(64.0), true, false),
    column("Restarts", Some(80.0), true, false),
    column("CPU", Some(64.0), true, true),
    column("Memory", Some(80.0), true, true),
    column("Node", Some(108.0), false, true),
    column("Age", Some(60.0), true, true),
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
    /// What the metrics server said about the pods; `None` until it answered.
    pub(super) usage: Option<Arc<PodsUsage>>,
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
            usage: None,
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

/// How many pods the list shows right now, for the pod pane's "Back to Pods (N)": the rows the
/// filter and the scope leave. `None` unless the answer is a complete list of rows: a partial list
/// would give a cut number, and no answer gives none (rule A1: never a guessed count).
pub(super) fn visible_count(
    result: Option<&QueryResult<Vec<PodRow>>>,
    (filter, scope): (&str, &NamespaceScope),
    sort: Sort,
) -> Option<usize> {
    match states::classify(result) {
        Body::Rows {
            rows,
            missing: None,
            ..
        } => Some(visible(rows, (filter, scope.spans_namespaces()), sort).len()),
        Body::Rows { .. }
        | Body::Connecting
        | Body::Forbidden(_)
        | Body::Failed(_)
        | Body::Unsupported(_) => None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one screen function: the states, the toolbar and the table, in the order they are drawn"
)]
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
    match states::classify(result) {
        Body::Connecting => {
            let mut columns = COLUMNS;
            if let Some(namespace) = columns.get_mut(NAMESPACE) {
                namespace.enabled = ctx.view.scope.spans_namespaces();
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
            states::refused(ui, ctx, "pods", error);
        }
        Body::Failed(error) => {
            let trust = if state.bulk.read_once() {
                states::Trust::Dropped
            } else {
                states::Trust::NeverAnswered
            };
            states::failed_with(ui, theme, ("pods", context_name(ctx)), error, trust);
        }
        Body::Unsupported(reason) => states::unsupported(ui, theme, "pods", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            let by_namespace = ctx.view.scope.spans_namespaces();
            state.bulk.mark_read();
            state.bulk.settle_sent(
                ctx.view.now,
                rows.iter()
                    .map(|r| (r.namespace.clone(), r.name.clone()))
                    .collect::<Vec<_>>()
                    .iter(),
            );
            offer_counts(ui.ctx(), rows, ctx.view.scope, missing);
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
                let plan = column_plan(ui.available_width(), ctx.view.scope, &state.bulk, narrowed);
                let hidden: Vec<&str> = plan.hidden.iter().map(|i| title_of(*i)).collect();
                ui.horizontal(|ui| bulk::toolbar(ui, theme, &mut state.bulk, wide, &hidden));
                if let Some(reason) = state.bulk.refused() {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(refused_words(reason))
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
                    let place = match ctx.view.scope {
                        NamespaceScope::All => states::EmptyScope::AllNamespaces {
                            context: context_name(ctx),
                        },
                        NamespaceScope::One(name) => states::EmptyScope::Namespace(name),
                        NamespaceScope::Several(set) => states::EmptyScope::Several(set.names()),
                    };
                    states::empty_scoped(ui, theme, "pods", place, live);
                }
            } else {
                usage::note(ui, theme, state.usage.as_deref());
                list(ui, ctx, state, rows, (narrowed, live));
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

fn object_of(pod: &PodRow, context: &ContextId) -> ObjectRef {
    ObjectRef {
        context: context.clone(),
        namespace: Some(pod.namespace.clone()),
        kind: ResourceKind::Pod,
        name: pod.name.clone(),
    }
}

fn list(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut PodsState,
    rows: &[PodRow],
    (narrowed, live): (bool, bool),
) {
    let by_namespace = ctx.view.scope.spans_namespaces();
    let mut shown = visible(rows, (ctx.filter(), by_namespace), state.sort);
    if shown.is_empty() {
        no_match(ui, ctx, rows.len());
        return;
    }
    let used = state.usage.clone();
    usage::sort(&mut shown, state.sort, used.as_deref());
    let columns = column_plan(ui.available_width(), ctx.view.scope, &state.bulk, narrowed).columns;
    let protected = state.bulk.refused().is_some();
    state.bulk.retain_existing(
        rows.iter()
            .map(|r| (r.namespace.clone(), r.name.clone()))
            .collect::<Vec<_>>()
            .iter(),
    );
    let key_of = |r: &&PodRow| (r.namespace.clone(), r.name.clone());
    let keys: Vec<bulk::PodKey> = shown.iter().map(key_of).collect();
    // The select-all box sits in the header's first cell, drawn over it after the table.
    let header = egui::Rect::from_min_size(
        ui.cursor().min,
        egui::vec2(ui.available_width(), table::HEADER_HEIGHT),
    );
    let header_cell =
        egui::Rect::from_min_size(header.min, egui::vec2(CHECK_WIDTH, table::HEADER_HEIGHT));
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
    let mut events = table::show(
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
                    check_cell(ui, &ctx.theme.palette, &mut state.bulk, pod);
                } else if col == CPU || col == MEMORY {
                    usage::cell(ui, &ctx.theme, used.as_deref(), (pod, col));
                } else {
                    let sent = state.bulk.sent_at(&key_of(pod));
                    let dim = is_old(ui.ctx(), &pod.namespace, live);
                    cell(ui, ctx, pod, (col, dim, sent), &mut scope_pick);
                }
            }
        },
    );
    let object = |row: usize| {
        let (pod, context) = shown.get(row).copied().zip(ctx.view.current)?;
        Some(object_of(pod, context))
    };
    events.menus(ctx.nav, &object, shown.len());
    if !protected {
        select_all(ui, &ctx.theme.palette, header_cell, &mut state.bulk, &keys);
    }
    if !narrowed {
        state.bulk.widths.grips(ui, &ctx.theme, header, &columns);
    }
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
fn check_cell(ui: &mut Ui, p: &theme::Palette, bulk: &mut bulk::Bulk, pod: &PodRow) {
    let key = (pod.namespace.clone(), pod.name.clone());
    let on = bulk.ticked.contains(&key);
    if tick_bare(ui, p, on, &format!("Select {}", pod.name)) {
        if on {
            bulk.ticked.remove(&key);
        } else {
            bulk.ticked.insert(key);
        }
    }
}

/// The header's select-all box: ticks every pod as shown, or clears them when all are ticked.
fn select_all(
    ui: &mut Ui,
    p: &theme::Palette,
    rect: egui::Rect,
    bulk: &mut bulk::Bulk,
    shown: &[bulk::PodKey],
) {
    let ticked = shown.iter().filter(|k| bulk.ticked.contains(k)).count();
    let mark = match ticked {
        0 => Mark::Off,
        n if n == shown.len() => Mark::On,
        _ => Mark::Part,
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(10.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if tick_bare(&mut child, p, mark, "Select all") {
        bulk.toggle_all(shown);
    }
}

/// The status pill of a list that is not live: an outline in the muted ink, with no colour that
/// says the pod is fine or failing now (U5).
fn outlined_pill(ui: &mut Ui, p: &theme::Palette, text: &str) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, p.line_2))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin {
            left: 7,
            right: 8,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().interact_size.y = 19.0;
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(6.0), egui::Sense::hover());
                ui.painter()
                    .circle_stroke(dot.center(), 2.5, egui::Stroke::new(1.5, p.ink_3));
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::semibold_font(12.0))
                            .color(p.ink_3),
                    )
                    .selectable(false)
                    .truncate(),
                );
            });
        })
        .response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
}

/// What the table draws: the columns that fit, and what the window was too narrow for.
struct ColumnPlan {
    columns: [Column; 10],
    /// Columns that are on (the scope and the Columns menu) but dropped for width, in the order
    /// they went.
    hidden: Vec<usize>,
}

/// Works out the columns for `width` (U1): the namespace column only when the scope is all,
/// the ones the user turned off, and then whole columns in [`DROP_ORDER`]
/// until the rest fit, so no figure is cut.
fn column_plan(
    width: f32,
    scope: &NamespaceScope,
    bulk: &bulk::Bulk,
    narrowed: bool,
) -> ColumnPlan {
    let mut columns = COLUMNS;
    if let Some(namespace) = columns.get_mut(NAMESPACE) {
        namespace.enabled = scope.spans_namespaces();
    }
    if let Some(check) = columns.get_mut(CHECK) {
        // U10: a context that does not offer a delete has no tick column.
        check.enabled = bulk.refused().is_none();
    }
    for index in &bulk.hidden {
        if let Some(column) = columns.get_mut(*index) {
            column.enabled = false;
        }
    }
    if !narrowed {
        bulk.widths.apply(&mut columns);
    }
    let mut hidden = Vec::new();
    if let Some((last, first)) = DROP_ORDER.split_last() {
        hidden = table::drop_by_priority(&mut columns, first, width);
        if narrowed && let Some(name) = columns.get_mut(NAME) {
            // The name has its middle cut and leaves room for the status.
            name.min_width = NAME_BESIDE_PANE;
        }
        hidden.extend(table::drop_by_priority(&mut columns, &[*last], width));
    }
    ColumnPlan { columns, hidden }
}

/// A column's header words.
fn title_of(index: usize) -> &'static str {
    COLUMNS.get(index).map_or("", |c| c.title)
}

/// The line under the toolbar when the context offers no delete: decision 2's words for a
/// production context (changes go through a pull request), the gate's own words otherwise.
fn refused_words(reason: &str) -> String {
    if reason.contains("pull request") {
        "No bulk delete on production: changes go through a pull request.".to_owned()
    } else {
        format!("No bulk delete: {reason}")
    }
}

/// Offers the pod counts the namespace list shows beside each namespace. Only counts the rows
/// really hold: a namespace with no row is "0" only when the rows cover it (all namespaces, or this
/// one in scope, and a list that is not partial), otherwise it has no count (rule A1). Of several
/// in scope, the field itself gives no count to one that did not answer.
/// The shell's field reads them from the egui context under the key it documents (it
/// re-exports nothing for this), with this tuple type.
fn offer_counts(
    ctx: &egui::Context,
    rows: &[PodRow],
    scope: &NamespaceScope,
    missing: Option<&ResultScope>,
) {
    let complete = matches!(scope, NamespaceScope::All) && missing.is_none();
    let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    match missing {
        Some(ResultScope::Partial { .. }) => {}
        Some(ResultScope::Complete | ResultScope::Namespaces { .. }) | None => {
            counts.extend(scope.names().iter().map(|name| (name.as_str(), 0)));
        }
    }
    for row in rows {
        let n = counts.entry(row.namespace.as_str()).or_insert(0);
        *n = n.saturating_add(1);
    }
    let counts: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("ns-field-counts"), (pass, complete, counts));
    });
}

/// One cell of a visible row.
fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    pod: &PodRow,
    (col, dim, sent): (usize, bool, Option<SystemTime>),
    scope_pick: &mut Option<String>,
) {
    let p = ctx.theme.palette;
    // U5: what the row says about the cluster now (status, ready, restarts) is the last state
    // seen while the watch is down, so it goes to the muted ink.
    let point_in_time = if dim { p.ink_3 } else { p.ink };
    match col {
        NAME => match sent {
            None => {
                let font = name_cell::body(ui);
                name_cell(ui, &pod.name, font, p.ink);
            }
            Some(at) => {
                // U31: the delete was sent; the row stays until the watch confirms it.
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&pod.name).color(p.ink_3).strikethrough())
                            .truncate(),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Delete sent {} \u{b7} waiting for the watch to confirm",
                            crate::shell::format_hms(at, ctx.view.zone)
                        ))
                        .size(12.0)
                        .color(p.ink_3),
                    );
                });
            }
        },
        NAMESPACE => {
            if namespace_link(ui, &ctx.theme, &pod.namespace) {
                *scope_pick = Some(pod.namespace.clone());
            }
        }
        STATUS => {
            if dim {
                outlined_pill(ui, &p, &pod.status);
            } else {
                pill(ui, &p, pod_tone(&pod.phase, &pod.status), &pod.status);
            }
        }
        READY => text_cell(
            ui,
            RichText::new(format!("{}/{}", pod.ready.ready, pod.ready.total)).color(point_in_time),
        ),
        RESTARTS => {
            let text = RichText::new(pod.restarts.to_string());
            text_cell(
                ui,
                if dim {
                    text.color(p.ink_3)
                } else if pod.restarts > MANY_RESTARTS {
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
mod tests;
