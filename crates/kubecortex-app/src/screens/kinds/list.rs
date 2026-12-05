//! The generic table: the list's columns from `KindList::columns()`, one cell widget per cell
//! ([`super::cell`]), sorted by `Cell::sort_key` and nothing else (rule C5), filtered by name.
//! Virtualised by the shared table (rule D10).

use super::cell;
use super::{RowKey, State};
use crate::screens::ns_cell::with_age;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_core::{Cell, CellKey, KindList, KindRow};
use std::cmp::Ordering;

/// The Name column's index: the default sort.
pub(in crate::screens) const NAME: usize = 0;

/// Columns after this index are dropped, last first, when the window is narrow (the mock's
/// `narrow-hide`); the detail panel has every fact.
const FIRST_OPTIONAL: usize = 3;

/// Width in points of a column, by its heading. Layout only: the headings are the mock's.
fn width_of(title: &str) -> f32 {
    match title {
        "Kind" => 160.0,
        "Namespace" | "Type" | "Class" | "Volume" | "Role" | "Policy types" => 130.0,
        "Ready" | "Desired" | "Age" | "Status" | "Keys" | "Replicas" | "Capacity" | "Access"
        | "Reclaim" | "Default" | "Suspended" | "Duration" | "Completions" | "Min / max"
        | "Bound roles" | "Last run" | "Next run" => 100.0,
        "Ports" => 140.0,
        "CPU now / target" => 150.0,
        "Hosts" | "Pod selector" | "Service" | "Binding" | "Provisioner" => 180.0,
        "Target" => 200.0,
        "Subjects" => 210.0,
        "Claim" => 230.0,
        _ => 120.0,
    }
}

/// The table's columns for `list`.
pub(super) fn columns(list: KindList) -> Vec<Column> {
    list.columns()
        .iter()
        .enumerate()
        .map(|(index, title)| Column {
            title,
            width: (index != NAME).then(|| width_of(title)),
            min_width: 180.0,
            right: false,
            enabled: true,
            optional: index >= FIRST_OPTIONAL,
        })
        .collect()
}

/// What the user did in the list this frame, for the screen to act on.
#[derive(Debug, Default)]
pub(super) struct Picked {
    pub(super) sort: Option<usize>,
    pub(super) clicked: Option<RowKey>,
    pub(super) opened: Option<RowKey>,
}

/// The key a column sorts by; a row with no such cell sorts as having no value.
fn key_at(row: &KindRow, column: usize) -> CellKey<'_> {
    row.cells.get(column).map_or(CellKey::None, Cell::sort_key)
}

/// Whether a key stands for "no value", which sorts last whichever way the column runs.
fn missing(key: &CellKey<'_>) -> bool {
    matches!(key, CellKey::None | CellKey::Unknown)
}

/// Orders by the sorted column's `sort_key`, then by namespace and name (rule A7: a stable
/// tie-break, the same whichever way the column runs). Rows with no value stay last.
fn compare(a: &KindRow, b: &KindRow, sort: Sort) -> Ordering {
    let (ka, kb) = (key_at(a, sort.column), key_at(b, sort.column));
    let primary = match (missing(&ka), missing(&kb)) {
        (false, false) if sort.descending => ka.cmp(&kb).reverse(),
        (false, true) => Ordering::Less,
        (true, false) => Ordering::Greater,
        (false, false) | (true, true) => ka.cmp(&kb),
    };
    primary
        .then_with(|| a.namespace.cmp(&b.namespace))
        .then_with(|| a.name.cmp(&b.name))
}

/// Rows whose name contains `filter`, ignoring case, in display order.
pub(in crate::screens) fn visible<'a>(
    rows: &'a [KindRow],
    filter: &str,
    sort: Sort,
) -> Vec<&'a KindRow> {
    visible_in(rows, (filter, false), sort)
}

/// [`visible`], also matching the namespace when the list spans namespaces (`by_namespace`, the
/// mock's `lfMatch`).
pub(in crate::screens) fn visible_in<'a>(
    rows: &'a [KindRow],
    (filter, by_namespace): (&str, bool),
    sort: Sort,
) -> Vec<&'a KindRow> {
    let needle = filter.trim().to_lowercase();
    let hit = |text: &str| text.to_lowercase().contains(&needle);
    let mut shown: Vec<&KindRow> = rows
        .iter()
        .filter(|r| {
            needle.is_empty()
                || hit(&r.name)
                || (by_namespace && r.namespace.as_deref().is_some_and(hit))
        })
        .collect();
    shown.sort_by(|a, b| compare(a, b, sort));
    shown
}

/// Draws the table over `shown`; returns what was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    columns: &[Column],
    shown: &[&KindRow],
) -> Picked {
    let spec = TableSpec {
        id: "kinds-table",
        columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let key_of = |row: &KindRow| ctx.view.current.map(|context| RowKey::of(context, row));
    let p = ctx.theme.palette;
    let now = ctx.view.now;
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
            let Some(row) = shown.get(row) else {
                return;
            };
            match row.cells.get(col) {
                Some(value) if col == NAME => cell::draw_name(ui, &p, now, value),
                Some(value) => {
                    let namespace = row.namespace.as_deref();
                    match namespace
                        .filter(|_| columns.get(col).map(|c| c.title) == Some("Namespace"))
                    {
                        Some(name) => {
                            with_age(ui, &p, name, |ui| cell::draw(ui, &p, now, value));
                        }
                        None => cell::draw(ui, &p, now, value),
                    }
                }
                None => cell::draw(
                    ui,
                    &p,
                    now,
                    &Cell::Unknown {
                        reason: "the backend sent no value".to_owned(),
                    },
                ),
            }
        },
    );
    let object = |row: usize| {
        shown
            .get(row)
            .and_then(|r| key_of(r))
            .and_then(|key| key.object())
    };
    events.menus(ctx.nav, &object, shown.len());
    Picked {
        sort: events.header_clicked,
        clicked: events
            .row_clicked
            .and_then(|row| shown.get(row))
            .and_then(|r| key_of(r)),
        opened: events
            .row_double_clicked
            .and_then(|row| shown.get(row))
            .and_then(|r| key_of(r)),
    }
}
