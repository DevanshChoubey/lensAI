//! The Secrets table (`SCREENS.secrets` in `design/mock/index.html`): Name, Namespace, Type, Keys
//! and Age. Filtered by the header filter (name, type, namespace) and sorted by `CellKey`, the engine's own ordering (rule C5);
//! virtualised by the shared table (rule D10).

use super::{Key, State};
use crate::screens::ns_cell::with_age;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::{ContentCtx, matches_any};
use crate::theme;
use egui::{RichText, Ui};
use lensai_core::{CellKey, SecretRow, age_since};
use std::cmp::Ordering;

/// Column indexes, in the mock's order.
pub(super) const NAME: usize = 0;
const NAMESPACE: usize = 1;
const TYPE: usize = 2;
const KEYS: usize = 3;
const AGE: usize = 4;

/// The table's columns. Keys and Age are right-aligned numbers, as the mock's `.num`.
pub(super) fn columns() -> Vec<Column> {
    let fixed = |title, width, right, optional| Column {
        title,
        width: Some(width),
        min_width: 180.0,
        right,
        enabled: true,
        optional,
    };
    vec![
        Column {
            title: "Name",
            width: None,
            min_width: 180.0,
            right: false,
            enabled: true,
            optional: false,
        },
        fixed("Namespace", 130.0, false, false),
        fixed("Type", 240.0, false, true),
        fixed("Keys", 80.0, true, true),
        fixed("Age", 80.0, true, true),
    ]
}

/// The key a column sorts by. Keys sort as a whole number, Age oldest first, a secret with no
/// creation time last whichever way the column runs.
fn key_at(row: &SecretRow, column: usize) -> CellKey<'_> {
    match column {
        NAME => CellKey::Text(&row.name),
        NAMESPACE => CellKey::Text(&row.namespace),
        TYPE => CellKey::Text(&row.type_),
        KEYS => CellKey::Number(u64::try_from(row.keys.len()).unwrap_or(u64::MAX)),
        AGE => row.created.map_or(CellKey::None, CellKey::Time),
        _ => CellKey::Unknown,
    }
}

fn missing(key: &CellKey<'_>) -> bool {
    matches!(key, CellKey::None | CellKey::Unknown)
}

/// Orders by the sorted column, then by namespace and name (rule A7: the same tie-break whichever
/// way the column runs). Rows with no value stay last.
fn compare(a: &SecretRow, b: &SecretRow, sort: Sort) -> Ordering {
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

/// Whether the header filter lets `row` through: its name, its type, and its namespace while the
/// list spans namespaces (the mock's `lfAny(s[0], s[2], s[1])`, with the Wave 14 namespace rule).
/// Never a key name and never a value: only what the row shows is matched.
pub(super) fn matches(row: &SecretRow, filter: &str, by_namespace: bool) -> bool {
    let namespace = by_namespace.then_some(row.namespace.as_str());
    let fields = [Some(row.name.as_str()), Some(row.type_.as_str()), namespace];
    matches_any(filter, fields.into_iter().flatten())
}

/// The rows [`matches`] lets through, in display order.
pub(super) fn visible<'a>(
    rows: &'a [SecretRow],
    (filter, by_namespace): (&str, bool),
    sort: Sort,
) -> Vec<&'a SecretRow> {
    let mut shown: Vec<&SecretRow> = rows
        .iter()
        .filter(|r| matches(r, filter, by_namespace))
        .collect();
    shown.sort_by(|a, b| compare(a, b, sort));
    shown
}

/// What the user did in the table this frame.
#[derive(Debug, Default)]
pub(super) struct Picked {
    pub(super) sort: Option<usize>,
    pub(super) clicked: Option<Key>,
    pub(super) opened: Option<Key>,
}

/// Draws the table over `shown`; returns what was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    shown: &[&SecretRow],
    narrowed: bool,
) -> Picked {
    let mut columns = columns();
    if narrowed {
        table::drop_optional(&mut columns);
    }
    let spec = TableSpec {
        id: "secrets-table",
        columns: &columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let key_of = |row: &SecretRow| ctx.view.current.map(|context| Key::of(context, row));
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
            match col {
                NAME => {
                    text_cell_response(
                        ui,
                        RichText::new(&row.name)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    )
                    .on_hover_text(&row.name);
                }
                NAMESPACE => with_age(ui, &p, &row.namespace, |ui| {
                    text_cell(ui, RichText::new(&row.namespace).color(p.ink));
                }),
                TYPE => text_cell(ui, RichText::new(&row.type_).color(p.ink)),
                KEYS => text_cell(ui, RichText::new(row.keys.len().to_string()).color(p.ink)),
                AGE => match row.created {
                    Some(at) => text_cell(ui, RichText::new(age_since(at, now)).color(p.ink_3)),
                    None => text_cell(ui, RichText::new("unknown").color(p.ink_3)),
                },
                _ => {}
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

#[cfg(test)]
mod tests {
    //! provenance: derived from `design/mock/NOTES.md` at 15fb0ad, "List filter on Argo CD, Flux,
    //! Secrets and Helm (Wave 15)": Secrets match name, type and namespace, never key names and
    //! never values; in the app the list follows the namespace scope, and the Wave 14 rule holds
    //! (the namespace is matched only while the list spans more than one namespace). The row is
    //! fictional.
    use super::matches;
    use lensai_core::{SecretKey, SecretRow};

    fn row() -> SecretRow {
        SecretRow {
            name: "orders-queue".to_owned(),
            namespace: "checkout".to_owned(),
            type_: "kubernetes.io/basic-auth".to_owned(),
            keys: vec![SecretKey {
                name: "password".to_owned(),
                bytes: 72,
            }],
            created: None,
        }
    }

    #[test]
    fn name_and_type_match_in_any_scope() {
        for by_namespace in [true, false] {
            assert!(matches(&row(), "Orders", by_namespace));
            assert!(matches(&row(), "basic-auth", by_namespace));
        }
    }

    #[test]
    fn the_namespace_matches_only_while_the_list_spans_namespaces() {
        assert!(matches(&row(), "checkout", true));
        assert!(!matches(&row(), "checkout", false));
    }

    #[test]
    fn a_key_name_never_matches() {
        assert!(!matches(&row(), "password", true));
        assert!(!matches(&row(), "password", false));
    }
}
