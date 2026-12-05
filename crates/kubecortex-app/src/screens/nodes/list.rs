//! The Nodes table (`SCREENS.nodes` in `design/mock/index.html`): name, status, roles, zone,
//! version, CPU, memory, pods, age and a Cordon or Uncordon button per row. Every figure and word
//! is the row's or the engine's (rule C5); the screen sorts and filters for display only. The CPU
//! and Memory cells are `Api::node_usage`'s: a node with no figure says "unknown" and why, never
//! a zero (rule A1).

use super::words::{
    PodCounts, Usage, pods_text, roles_text, status_detail, status_label, status_tone, usage_text,
    version_text,
};
use super::{RowKey, State};
use crate::screens::beside_pane;
use crate::screens::name_cell::{self, name_cell};
use crate::screens::pill::pill;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use crate::theme::{Palette, Theme};
use egui::{Button, RichText, Ui, WidgetInfo, WidgetType, vec2};
use kubecortex_core::{Action, Cell, NodeRow, ObjectRef, ResourceKind, age_since};
use std::cmp::{Ordering, Reverse};

pub(super) const NAME: usize = 0;
const STATUS: usize = 1;
const ROLES: usize = 2;
const ZONE: usize = 3;
const VERSION: usize = 4;
pub(super) const CPU: usize = 5;
pub(super) const MEMORY: usize = 6;
const PODS: usize = 7;
const AGE: usize = 8;
const ACTIONS: usize = 9;

const fn column(title: &'static str, width: Option<f32>, right: bool, optional: bool) -> Column {
    Column {
        title,
        width,
        min_width: 160.0,
        right,
        enabled: true,
        optional,
    }
}

/// The mock's order, with Roles after Status: CPU is always shown, Memory and Pods go first when
/// the window is narrow (`narrow-hide`). Widths leave room for `3720m (93%)` and `14.6 GiB (91%)`.
pub(super) const COLUMNS: [Column; 10] = [
    column("Name", None, false, false),
    column("Status", Some(170.0), false, false),
    column("Roles", Some(80.0), false, true),
    column("Zone", Some(70.0), false, true),
    column("Version", Some(90.0), false, false),
    column("CPU", Some(110.0), true, false),
    column("Memory", Some(124.0), true, true),
    column("Pods", Some(100.0), true, true),
    column("Age", Some(52.0), true, false),
    column("", Some(48.0), true, false),
];

/// What the user did in the list this frame, for the screen to act on.
#[derive(Debug, Default)]
pub(super) struct Picked {
    pub(super) sort: Option<usize>,
    pub(super) clicked: Option<RowKey>,
    pub(super) opened: Option<RowKey>,
    pub(super) action: Option<(Action, ObjectRef)>,
}

/// Whether a click on the header of `column` sorts by it. Every data column does; the actions
/// column does not. CPU and Memory sort by the percent the engine gives (`NodeUsageCells`), never
/// by the label's text (rule C5).
pub(super) fn sortable(column: usize) -> bool {
    column != ACTIONS
}

/// Orders two optional percents, a node with no figure last whichever way the column runs.
fn by_percent(a: Option<u32>, b: Option<u32>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if descending => b.cmp(&a),
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Orders by the sorted column, then by name (rule A7: a stable tie-break, the same whichever way
/// the column runs).
fn compare(
    a: &NodeRow,
    b: &NodeRow,
    sort: Sort,
    (counts, usage): (&PodCounts, &Usage),
) -> Ordering {
    let usage_key = |row: &NodeRow| match sort.column {
        CPU => usage.cpu_percent(&row.name),
        _ => usage.memory_percent(&row.name),
    };
    if sort.column == CPU || sort.column == MEMORY {
        return by_percent(usage_key(a), usage_key(b), sort.descending)
            .then_with(|| a.name.cmp(&b.name));
    }
    let primary = match sort.column {
        STATUS => status_label(a).cmp(&status_label(b)),
        ROLES => a.roles.cmp(&b.roles),
        ZONE => a.zone.cmp(&b.zone),
        VERSION => a.kubelet_version.cmp(&b.kubelet_version),
        PODS => counts.of(&a.name).cmp(&counts.of(&b.name)),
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

/// Rows whose name, zone or role contains `filter`, ignoring case, in display order.
pub(super) fn visible<'a>(
    rows: &'a [NodeRow],
    filter: &str,
    sort: Sort,
    (counts, usage): (&PodCounts, &Usage),
) -> Vec<&'a NodeRow> {
    let needle = filter.trim().to_lowercase();
    let mut shown: Vec<&NodeRow> = rows
        .iter()
        .filter(|r| {
            needle.is_empty()
                || r.name.to_lowercase().contains(&needle)
                || r.zone
                    .as_ref()
                    .is_some_and(|z| z.to_lowercase().contains(&needle))
                || r.roles.iter().any(|x| x.to_lowercase().contains(&needle))
        })
        .collect();
    shown.sort_by(|a, b| compare(a, b, sort, (counts, usage)));
    shown
}

/// The object a button acts on, in the context that is open now. Nodes belong to no namespace.
pub(super) fn target_of(ctx: &ContentCtx<'_>, row: &NodeRow) -> Option<ObjectRef> {
    Some(ObjectRef {
        context: ctx.view.current?.clone(),
        namespace: None,
        kind: ResourceKind::Node,
        name: row.name.clone(),
    })
}

/// The action the Cordon-or-Uncordon button of `row` asks for: a cordoned node is uncordoned.
pub(super) fn cordon_action(row: &NodeRow) -> Action {
    if row.unschedulable {
        Action::UncordonNode
    } else {
        Action::CordonNode
    }
}

/// Draws the table over `shown`; returns what was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    shown: &[&NodeRow],
    (counts, usage): (&PodCounts, &Usage),
    narrowed: bool,
) -> Picked {
    let mut columns = COLUMNS;
    if narrowed {
        beside_pane::fit_columns(ui, &ctx.theme, &mut columns);
    }
    let spec = TableSpec {
        id: "nodes-table",
        columns: &columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let mut picked = Picked::default();
    let key_of = |row: &NodeRow| {
        ctx.view.current.map(|context| RowKey {
            context: context.clone(),
            name: row.name.clone(),
        })
    };
    let mut events = table::show(
        ui,
        &ctx.theme,
        &spec,
        &|row| {
            shown
                .get(row)
                .and_then(|r| key_of(r))
                .is_some_and(|key| state.selected.as_ref() == Some(&key))
        },
        &mut |ui, row, col| {
            if let Some(node) = shown.get(row) {
                cell(ui, ctx, node, (counts, usage), col, &mut picked);
            }
        },
    );
    let object = |row: usize| {
        shown
            .get(row)
            .and_then(|r| key_of(r))
            .map(|key| key.object())
    };
    events.menus(ctx.nav, &object, shown.len());
    picked.sort = events.header_clicked;
    picked.clicked = events
        .row_clicked
        .and_then(|row| shown.get(row))
        .and_then(|r| key_of(r));
    picked.opened = events
        .row_double_clicked
        .and_then(|row| shown.get(row))
        .and_then(|r| key_of(r));
    picked
}

/// One cell of a visible row.
fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    row: &NodeRow,
    (counts, usage): (&PodCounts, &Usage),
    col: usize,
    picked: &mut Picked,
) {
    let p = ctx.theme.palette;
    match col {
        NAME => {
            let font = name_cell::body(ui);
            name_cell(ui, &row.name, font, p.ink);
        }
        STATUS => {
            let response = pill(ui, &p, status_tone(row), &status_label(row));
            if let Some(detail) = status_detail(row) {
                response.on_hover_text(detail);
            }
        }
        ROLES => text_cell(ui, RichText::new(roles_text(row)).color(p.ink_3)),
        ZONE => text_cell(
            ui,
            RichText::new(row.zone.as_deref().unwrap_or("not set")).color(p.ink_3),
        ),
        VERSION => text_cell(ui, RichText::new(version_text(row)).color(p.ink)),
        CPU => usage_cell(ui, &p, usage.cpu(&row.name), usage),
        MEMORY => usage_cell(ui, &p, usage.memory(&row.name), usage),
        PODS => {
            let (text, why) = pods_text(counts, row);
            let color = if why.is_some() { p.ink_3 } else { p.ink };
            let response = text_cell_response(ui, RichText::new(text).color(color));
            if let Some(why) = why {
                response.on_hover_text(why);
            }
        }
        AGE => text_cell(
            ui,
            RichText::new(row.created.map_or_else(
                || "unknown".to_owned(),
                |created| age_since(created, ctx.view.now),
            ))
            .color(p.ink_3),
        ),
        ACTIONS => actions_cell(ui, ctx, row, picked),
        _ => {}
    }
}

/// A CPU or Memory cell: the engine's label in the colour of its tone, or "unknown" with the
/// reason on hover. Before the first metrics answer the cell says so.
fn usage_cell(ui: &mut Ui, p: &Palette, cell: Option<&Cell>, usage: &Usage) {
    let (text, color, why) = usage_text(p, cell, usage);
    let response = text_cell_response(ui, RichText::new(text).color(color));
    if let Some(why) = why {
        response.on_hover_text(why);
    }
}

/// The Cordon or Uncordon button (`.rowacts` in the mock). It asks for a confirmation; it changes
/// nothing. Drain is in the detail panel, where its consequences are in view.
fn actions_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &NodeRow, picked: &mut Picked) {
    let Some(target) = target_of(ctx, row) else {
        return;
    };
    let action = cordon_action(row);
    let icon = if row.unschedulable {
        egui_phosphor::regular::PLAY
    } else {
        egui_phosphor::regular::PAUSE
    };
    if icon_button(ui, &ctx.theme, icon, action.verb(), &row.name) {
        picked.action = Some((action, target));
    }
}

/// A frameless icon button named "<verb> <name>" for assistive technology and tests.
fn icon_button(ui: &mut Ui, theme: &Theme, icon: &str, verb: &str, name: &str) -> bool {
    let response = ui.add(
        Button::new(RichText::new(icon).size(15.0).color(theme.palette.ink_2))
            .frame(false)
            .min_size(vec2(28.0, 28.0)),
    );
    let label = format!("{verb} {name}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let clicked = response.clicked();
    response.on_hover_text(verb);
    clicked
}
