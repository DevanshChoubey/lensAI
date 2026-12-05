//! A virtualised table (rule D10): only the rows in view are laid out, however many there are.
//! It follows `.t` in `design/mock/index.html`: sticky header in `ink-3` 12 px, 10 px cell
//! padding, a 1 px rule under each row, hover on `sheet-2`, selection on a neutral fill (`sheet-3`)
//! with a 3 px accent bar on the left (Wave 19, U4).
//!
//! The table knows nothing about pods. It lays out columns, draws the header and the row
//! chrome, and calls back for each visible cell. Sorting is the caller's: the table reports a
//! header click and draws the arrow.

use crate::menu::{self, Pressed};
use crate::shell::NavItem;
use crate::theme::Theme;
use egui::{Align, Layout, Rect, RichText, Sense, Stroke, Ui, UiBuilder, vec2};
use egui_phosphor::regular::{CARET_DOWN, CARET_UP};
use kubecortex_core::Density;
use kubecortex_core::ObjectRef;

/// Height of one compact body row: 8 px padding twice around a 19 px pill, plus the rule.
const COMPACT_ROW_HEIGHT: f32 = 38.0;
/// Height of one comfortable body row: 12 px padding twice (the mock's
/// `html[data-density="comfortable"] .t td`), 8 px more than compact.
const COMFORTABLE_ROW_HEIGHT: f32 = 46.0;

/// Height of one row in the Compact row setting (Wave 19, U19: the mock's `rowh=28`).
const DENSE_ROW_HEIGHT: f32 = 28.0;

fn density_id() -> egui::Id {
    egui::Id::new("lens-table-density")
}

fn dense_id() -> egui::Id {
    egui::Id::new("lens-table-dense")
}

/// Turns the Compact row setting (28 px rows) on or off for every table in this egui context
/// (Wave 19, U19). Off is today's height, whatever [`set_density`] says. It is named for the
/// mock's "Compact" setting; [`Density::Compact`] is the 38 px height that was already the
/// default, which is why this is its own flag. Settings > Appearance sets it.
pub(crate) fn set_dense(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(dense_id(), on));
}

/// Sets the row density every table in this egui context draws with (Settings > Appearance).
pub(crate) fn set_density(ctx: &egui::Context, density: Density) {
    ctx.data_mut(|d| d.insert_temp(density_id(), density));
}

/// Height of one body row at the density in force; compact until [`set_density`] says otherwise.
pub(crate) fn row_height(ctx: &egui::Context) -> f32 {
    if ctx
        .data(|d| d.get_temp::<bool>(dense_id()))
        .unwrap_or(false)
    {
        return DENSE_ROW_HEIGHT;
    }
    match ctx
        .data(|d| d.get_temp::<Density>(density_id()))
        .unwrap_or(Density::Compact)
    {
        Density::Compact => COMPACT_ROW_HEIGHT,
        Density::Comfortable => COMFORTABLE_ROW_HEIGHT,
    }
}
/// Height of the header row.
pub(super) const HEADER_HEIGHT: f32 = 32.0;
/// Cell padding on each side.
const CELL_PAD: f32 = 10.0;

/// One column.
#[derive(Debug, Clone, Copy)]
pub(super) struct Column {
    /// The header text.
    pub title: &'static str,
    /// Width in points; `None` makes this the one flexible column, which takes what is left.
    pub width: Option<f32>,
    /// Narrowest the flexible column may get.
    pub min_width: f32,
    /// Right-aligned (numbers).
    pub right: bool,
    /// Whether the column is drawn at all (the Pods table drops Namespace inside one namespace).
    pub enabled: bool,
    /// Dropped when the window is too narrow (the mock's `narrow-hide`), last one first.
    pub optional: bool,
}

/// Drops whole columns, in the order `order` names them, until the enabled ones fit `width`
/// (Wave 19, U1). A column is never narrowed or cut, so no figure is ever clipped; the flexible
/// column counts at its minimum. Returns the columns it turned off, in the order they went, for
/// "N columns hidden". Columns not named in `order` (the name) are never dropped. Re-runs every
/// frame, so a resize brings them back in the reverse order.
pub(super) fn drop_by_priority(columns: &mut [Column], order: &[usize], width: f32) -> Vec<usize> {
    let needed = |columns: &[Column]| -> f32 {
        columns
            .iter()
            .filter(|c| c.enabled)
            .map(|c| c.width.unwrap_or(c.min_width))
            .sum()
    };
    let mut hidden = Vec::new();
    for index in order {
        if needed(columns) <= width {
            break;
        }
        if let Some(column) = columns.get_mut(*index)
            && column.enabled
        {
            column.enabled = false;
            hidden.push(*index);
        }
    }
    hidden
}

/// What a column sort is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sort {
    /// Index into the table's columns.
    pub column: usize,
    /// Largest first.
    pub descending: bool,
}

impl Sort {
    /// What a click on `column`'s header does: a new column sorts ascending, the same column
    /// flips direction.
    pub(super) fn clicked(self, column: usize) -> Self {
        if self.column == column {
            Self {
                column,
                descending: !self.descending,
            }
        } else {
            Self {
                column,
                descending: false,
            }
        }
    }
}

/// What the user did in one frame.
#[derive(Debug, Default)]
pub(super) struct TableEvents {
    /// A body row was clicked (index into the rows as shown).
    pub row_clicked: Option<usize>,
    /// A body row was double-clicked (index into the rows as shown); `row_clicked` is set too.
    pub row_double_clicked: Option<usize>,
    /// A sortable header was clicked (index into the columns).
    pub header_clicked: Option<usize>,
    /// The visible rows, for their menus ([`TableEvents::menus`]).
    rows: Vec<(usize, egui::Response)>,
}

impl TableEvents {
    /// Gives each visible row the menu of the object it stands for on the screen `item` (Wave 22
    /// Y6). `object` names a row's object, over every row as shown. "Open" becomes a click on the
    /// row that has the object now; a press that opens a new tab is no click.
    pub(super) fn menus(
        &mut self,
        item: NavItem,
        object: &dyn Fn(usize) -> Option<ObjectRef>,
        row_count: usize,
    ) {
        for (row, response) in std::mem::take(&mut self.rows) {
            let Some(own) = object(row) else {
                continue;
            };
            match menu::object(&response, item, &own) {
                Pressed::Nothing => {}
                Pressed::Open(wanted) => {
                    self.row_clicked =
                        (0..row_count).find(|r| object(*r).as_ref() == Some(&wanted));
                }
                Pressed::NewTab => {
                    self.row_clicked = None;
                    self.row_double_clicked = None;
                }
            }
        }
    }

    /// The same for objects of a custom kind, which can be deleted and have no page.
    pub(super) fn custom_menus(
        &mut self,
        object: &dyn Fn(usize) -> Option<kubecortex_core::GatedPatchTarget>,
    ) {
        for (row, response) in std::mem::take(&mut self.rows) {
            if let Some(target) = object(row) {
                menu::custom(&response, &target);
            }
        }
    }

    /// The same for the rows of the Namespaces list; `name` is a row's namespace.
    pub(super) fn namespace_menus(&mut self, name: &dyn Fn(usize) -> Option<String>) {
        for (row, response) in std::mem::take(&mut self.rows) {
            if let Some(name) = name(row) {
                menu::namespace(&response, &name, true);
            }
        }
    }
}

/// Which columns fit in `width`, in order. Optional columns are dropped from the right until the
/// rest fit.
pub(super) fn visible_columns(columns: &[Column], width: f32) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..columns.len())
        .filter(|i| columns.get(*i).is_some_and(|c| c.enabled))
        .collect();
    let needed = |shown: &[usize]| -> f32 {
        shown
            .iter()
            .filter_map(|i| columns.get(*i))
            .map(|c| c.width.unwrap_or(c.min_width))
            .sum()
    };
    while needed(&shown) > width {
        let Some(pos) = shown
            .iter()
            .rposition(|i| columns.get(*i).is_some_and(|c| c.optional))
        else {
            break;
        };
        shown.remove(pos);
    }
    shown
}

/// The width of each shown column: fixed ones as given, the flexible one gets the rest.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn widths(columns: &[Column], shown: &[usize], total: f32) -> Vec<f32> {
    let fixed: f32 = shown
        .iter()
        .filter_map(|i| columns.get(*i))
        .filter_map(|c| c.width)
        .sum();
    shown
        .iter()
        .filter_map(|i| columns.get(*i))
        .map(|c| c.width.unwrap_or_else(|| (total - fixed).max(c.min_width)))
        .collect()
}

/// Scrolls the table whose [`TableSpec::id`] is `id`, drawn under `ui`, so row `index` is in view
/// (the arrow keys moved the selection there).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn scroll_row_into_view(ui: &Ui, id: &str, index: usize) {
    let id = ui.make_persistent_id(egui::Id::new(id));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let height = row_height(ui.ctx());
    let top = height * f32::from(u16::try_from(index).unwrap_or(u16::MAX));
    // The line under a list beside a pane takes some of the height (`beside_pane`).
    let view =
        (ui.available_height() - HEADER_HEIGHT - super::beside_pane::NOTE_HEIGHT).max(height);
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + height > scroll.offset.y + view {
        scroll.offset.y = top + height - view;
    }
    scroll.store(ui.ctx(), id);
}

/// What a table needs besides its columns.
pub(super) struct TableSpec<'a> {
    /// Distinguishes this table's scroll state from others.
    pub id: &'a str,
    /// The columns, all of them; narrow windows hide the optional ones.
    pub columns: &'a [Column],
    /// The current sort, drawn as an arrow on its header.
    pub sort: Sort,
    /// How many rows there are.
    pub row_count: usize,
}

/// Draws the table and returns what the user did. `selected(row)` says whether a row is
/// highlighted; `cell(ui, row, column)` draws one cell of a visible row.
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    spec: &TableSpec<'_>,
    selected: &dyn Fn(usize) -> bool,
    cell: &mut dyn FnMut(&mut Ui, usize, usize),
) -> TableEvents {
    show_titled(ui, theme, spec, None, selected, cell)
}

/// Like [`show`], with the header texts from `titles` (by column index) where the columns come
/// from the server and their headings are not known at compile time. A column with no entry keeps
/// its [`Column::title`].
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show_titled(
    ui: &mut Ui,
    theme: &Theme,
    spec: &TableSpec<'_>,
    titles: Option<&[String]>,
    selected: &dyn Fn(usize) -> bool,
    cell: &mut dyn FnMut(&mut Ui, usize, usize),
) -> TableEvents {
    let total = ui.available_width();
    let row_height = row_height(ui.ctx());
    let shown = visible_columns(spec.columns, total);
    let widths = widths(spec.columns, &shown, total);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let mut events = TableEvents {
        header_clicked: header(ui, theme, spec, titles, &shown, &widths),
        ..TableEvents::default()
    };
    egui::ScrollArea::vertical()
        .id_salt(spec.id)
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .show_rows(ui, row_height, spec.row_count, |ui, range| {
            for row in range {
                let (rect, _) = ui.allocate_exact_size(vec2(total, row_height), Sense::hover());
                let id = ui.id().with(("row", row));
                let response = ui.interact(rect, id, Sense::click());
                paint_row(ui, theme, rect, selected(row), response.hovered());
                if response.clicked() {
                    events.row_clicked = Some(row);
                }
                if response.double_clicked() {
                    events.row_double_clicked = Some(row);
                }
                events.rows.push((row, response));
                let mut x = rect.left();
                for (col, width) in shown.iter().zip(&widths) {
                    let cell_rect = Rect::from_min_size(
                        egui::pos2(x, rect.top()),
                        vec2(*width, row_height - 1.0),
                    );
                    x += width;
                    let right = spec.columns.get(*col).is_some_and(|c| c.right);
                    cell_ui(ui, cell_rect, right, |ui| cell(ui, row, *col));
                }
            }
        });
    events
}

/// How many placeholder rows a loading table draws (owner decision 7); they fade, so the number
/// is not a count of anything.
pub(super) const SKELETON_ROWS: usize = 10;

/// A table that has had no answer yet: the real headers (no sort arrow, no click) over
/// [`SKELETON_ROWS`] rows of bars shaped like each column (a long bar for a name, a pill for a
/// status, a short bar for a number). The rows are inert: no hover, no click, no pointer.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show_skeleton(ui: &mut Ui, theme: &Theme, columns: &[Column]) {
    let total = ui.available_width();
    let row_height = row_height(ui.ctx());
    let shown = visible_columns(columns, total);
    let widths = widths(columns, &shown, total);
    let spec = TableSpec {
        id: "skeleton-table",
        columns,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: SKELETON_ROWS,
    };
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    // The headers are the screen's own words; a click on one does nothing while nothing is read.
    let _ = header(ui, theme, &spec, None, &shown, &widths);
    for row in 0..SKELETON_ROWS {
        let (rect, _) = ui.allocate_exact_size(vec2(total, row_height), Sense::hover());
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme.palette.line),
        );
        let mut x = rect.left();
        for (col, width) in shown.iter().zip(&widths) {
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.top()), vec2(*width, row_height - 1.0));
            x += width;
            let Some(column) = columns.get(*col) else {
                continue;
            };
            let shape = crate::skeleton::cell_shape(column.title, column.right);
            cell_ui(ui, cell_rect, column.right, |ui| {
                crate::skeleton::cell(
                    ui,
                    shape,
                    (row, *col),
                    SKELETON_ROWS,
                    *width - 2.0 * CELL_PAD,
                );
            });
        }
    }
}

/// Runs `add` in a cell: padded, vertically centred, clipped to the cell.
fn cell_ui(ui: &mut Ui, rect: Rect, right: bool, add: impl FnOnce(&mut Ui)) {
    let layout = if right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    let builder = UiBuilder::new()
        .max_rect(rect.shrink2(vec2(CELL_PAD, 0.0)))
        .layout(layout);
    // A child of its own: the row's room is taken already, and a scope would move the cursor of the
    // table to the bottom of this cell's content.
    let mut cell = ui.new_child(builder);
    cell.set_clip_rect(cell.clip_rect().intersect(rect));
    add(&mut cell);
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_row(ui: &Ui, theme: &Theme, rect: Rect, selected: bool, hovered: bool) {
    let p = &theme.palette;
    let painter = ui.painter();
    if selected {
        // U4: a neutral fill and a 3 px accent bar, so a selection does not read as an error
        // (`--sheet-3` is `p.sheet_3`; area A's new theme token will replace this local choice).
        painter.rect_filled(rect, 0.0, p.sheet_3);
        let bar = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
        painter.rect_filled(bar, 0.0, p.accent);
    } else if hovered {
        painter.rect_filled(rect, 0.0, p.sheet_2);
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, p.line),
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// Draws the header row; returns the column whose header was clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn header(
    ui: &mut Ui,
    theme: &Theme,
    spec: &TableSpec<'_>,
    titles: Option<&[String]>,
    shown: &[usize],
    widths: &[f32],
) -> Option<usize> {
    let p = &theme.palette;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEADER_HEIGHT), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, p.line),
    );
    let mut clicked = None;
    let mut x = rect.left();
    for (col, width) in shown.iter().zip(widths) {
        let cell_rect = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(*width, rect.height()));
        x += width;
        let Some(column) = spec.columns.get(*col) else {
            continue;
        };
        let active = spec.sort.column == *col;
        let colour = if active { p.ink } else { p.ink_3 };
        cell_ui(ui, cell_rect, column.right, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let arrow = active.then_some(if spec.sort.descending {
                CARET_DOWN
            } else {
                CARET_UP
            });
            // In a right-to-left cell the first widget lands rightmost: arrow, then title.
            let mut title = |ui: &mut Ui| {
                let label = egui::Label::new(
                    RichText::new(
                        titles
                            .and_then(|t| t.get(*col))
                            .map_or(column.title, String::as_str),
                    )
                    .font(egui::FontId::proportional(12.0))
                    .color(colour),
                )
                .sense(Sense::click());
                let response = ui.add(label);
                if response.clicked() {
                    clicked = Some(*col);
                }
                response.on_hover_cursor(egui::CursorIcon::PointingHand);
            };
            let mark = |ui: &mut Ui| {
                if let Some(glyph) = arrow {
                    ui.label(RichText::new(glyph).size(12.0).color(p.ink_2));
                }
            };
            if column.right {
                mark(ui);
                title(ui);
            } else {
                title(ui);
                mark(ui);
            }
        });
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(width: Option<f32>, optional: bool) -> Column {
        Column {
            title: "c",
            width,
            enabled: true,
            min_width: 100.0,
            right: false,
            optional,
        }
    }

    // provenance: derived from the mock's `narrow-hide` (optional columns go when narrow) and
    // plain arithmetic on the widths below.
    #[test]
    fn narrow_windows_drop_optional_columns_from_the_right() {
        let columns = [
            col(None, false),
            col(Some(100.0), false),
            col(Some(100.0), true),
            col(Some(100.0), true),
        ];
        assert_eq!(visible_columns(&columns, 400.0), vec![0, 1, 2, 3]);
        assert_eq!(visible_columns(&columns, 399.0), vec![0, 1, 2]);
        assert_eq!(visible_columns(&columns, 299.0), vec![0, 1]);
        // Nothing optional left to drop: the rest stay, the window just clips.
        assert_eq!(visible_columns(&columns, 10.0), vec![0, 1]);
    }

    // provenance: derived from U1 (design/mock/NOTES.md, Wave 19): whole columns drop in a fixed
    // order until the rest fit, never cut; arithmetic on the widths below (min of the flexible
    // column 100, fixed 100 each).
    #[test]
    fn columns_drop_whole_in_priority_order_and_return_when_there_is_room() {
        let mut columns = [
            col(None, false),
            col(Some(100.0), false),
            col(Some(100.0), false),
            col(Some(100.0), false),
        ];
        // Drop 3 first, then 2.
        let order = [3, 2];
        assert_eq!(
            drop_by_priority(&mut columns, &order, 400.0),
            Vec::<usize>::new()
        );
        assert_eq!(drop_by_priority(&mut columns, &order, 399.0), vec![3]);
        assert!(!columns[3].enabled && columns[2].enabled);
        let mut again = [
            col(None, false),
            col(Some(100.0), false),
            col(Some(100.0), false),
            col(Some(100.0), false),
        ];
        assert_eq!(drop_by_priority(&mut again, &order, 250.0), vec![3, 2]);
        // The name column is not in the order and stays.
        assert_eq!(
            drop_by_priority(&mut again, &order, 10.0),
            Vec::<usize>::new()
        );
        assert!(again[0].enabled && again[1].enabled);
    }

    // provenance: derived from U19 (rowh=28) and U4 (the dense flag is local; off is today's).
    #[test]
    fn the_compact_setting_is_28_px_and_off_keeps_todays_height() {
        let ctx = egui::Context::default();
        assert!((row_height(&ctx) - 38.0).abs() < f32::EPSILON);
        set_dense(&ctx, true);
        assert!((row_height(&ctx) - 28.0).abs() < f32::EPSILON);
        set_dense(&ctx, false);
        assert!((row_height(&ctx) - 38.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_flexible_column_takes_what_is_left_but_not_less_than_its_minimum() {
        let columns = [col(None, false), col(Some(100.0), false)];
        assert_eq!(widths(&columns, &[0, 1], 500.0), vec![400.0, 100.0]);
        assert_eq!(widths(&columns, &[0, 1], 150.0), vec![100.0, 100.0]);
    }

    #[test]
    fn a_header_click_flips_the_same_column_and_resets_a_new_one() {
        let sort = Sort {
            column: 0,
            descending: false,
        };
        assert!(sort.clicked(0).descending);
        assert!(!sort.clicked(0).clicked(0).descending);
        assert_eq!(
            sort.clicked(2),
            Sort {
                column: 2,
                descending: false
            }
        );
    }

    // provenance: derived from the owner's feedback ("a right pane should open in single click")
    // and the mock's rule (design/mock/NOTES.md, Object side pane): a click on a widget inside a
    // row (the select checkbox) belongs to that widget; only a click elsewhere on the row is a
    // row click that opens the pane.
    #[test]
    fn a_checkbox_inside_a_row_is_not_a_row_click_but_the_rest_of_the_row_is() {
        use egui_kittest::{Harness, kittest::Queryable};
        let columns = [
            Column {
                title: "",
                width: Some(200.0),
                enabled: true,
                min_width: 200.0,
                right: false,
                optional: false,
            },
            col(None, false),
        ];
        let mut harness = Harness::new_ui_state(
            |ui, state: &mut (bool, Option<usize>)| {
                let spec = TableSpec {
                    id: "t",
                    columns: &columns,
                    sort: Sort {
                        column: 1,
                        descending: false,
                    },
                    row_count: 2,
                };
                let events = show(
                    ui,
                    &Theme::light(),
                    &spec,
                    &|_| false,
                    &mut |ui, row, col| match (row, col) {
                        (0, 0) => {
                            let p = Theme::light().palette;
                            if crate::tick::tick(ui, &p, state.0, "Select row zero") {
                                state.0 = !state.0;
                            }
                        }
                        (_, 1) => {
                            ui.add(egui::Label::new(format!("row {row}")).selectable(false));
                        }
                        _ => {}
                    },
                );
                if events.row_clicked.is_some() {
                    state.1 = events.row_clicked;
                }
            },
            (false, None),
        );
        harness.run();
        harness.get_by_label("Select row zero").click();
        harness.run_steps(3);
        assert!(harness.state().0, "the checkbox took the click");
        assert_eq!(harness.state().1, None, "and the row did not");
        harness.get_by_label("row 1").click();
        harness.run_steps(3);
        assert_eq!(harness.state().1, Some(1));
    }

    // derived: the coordinator's report (StatefulSets beside a pane: rows 29 points apart). A row
    // is `row_height` high whatever its last cell holds, and so is a placeholder row.
    #[test]
    fn rows_are_one_row_height_apart_whatever_their_last_cell_holds() {
        use egui_kittest::{Harness, kittest::Queryable};
        let columns = [col(None, false)];
        let mut h = Harness::new_ui(|ui| {
            let spec = TableSpec {
                id: "t",
                columns: &columns,
                sort: Sort {
                    column: 1,
                    descending: false,
                },
                row_count: 3,
            };
            let theme = Theme::light();
            ui.scope(|ui| {
                ui.set_max_height(300.0);
                show(ui, &theme, &spec, &|_| false, &mut |ui, row, _| {
                    ui.add(egui::Label::new(format!("row {row}")));
                });
            });
        });
        h.run();
        let y = |h: &Harness<'_>, row: &str| h.get_by_label(row).rect().center().y;
        assert!((y(&h, "row 1") - y(&h, "row 0") - 38.0).abs() < 0.5);
        assert!((y(&h, "row 2") - y(&h, "row 1") - 38.0).abs() < 0.5);
    }

    #[test]
    fn placeholder_rows_are_one_row_height_apart() {
        let height = std::rc::Rc::new(std::cell::Cell::new(0.0));
        let seen = height.clone();
        let columns = [col(None, false)];
        let mut h = egui_kittest::Harness::new_ui(move |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let top = ui.cursor().top();
            show_skeleton(ui, &Theme::light(), &columns);
            seen.set(ui.cursor().top() - top);
        });
        h.run_steps(2);
        assert!(
            (height.get() - (32.0 + 10.0 * 38.0)).abs() < 0.5,
            "{}",
            height.get()
        );
    }
}
