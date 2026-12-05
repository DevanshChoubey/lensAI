//! A list's table beside an open side pane (`list25` in `design/mock/index.html`, Wave 25): the
//! name stays readable, whole columns go until the rest fit, and a line under the table says how
//! many went. No cell is cut.

use super::table::{Column, drop_by_priority};
use crate::theme::Theme;
use egui::{Align, Label, Layout, Rect, RichText, Ui, UiBuilder, Vec2, pos2, vec2};

/// The least the name column keeps beside a pane.
const NAME_ROOM: f32 = 200.0;
/// What it gives way to for a column that says whether an object is well.
const NAME_LEAST: f32 = 160.0;
/// The least a flexible column of a small table has.
const SMALL_LEAST: f32 = 120.0;
/// Height of the "N columns hidden" line. It is under the table, so opening a pane moves no row
/// (the second click of a double click must land on the same one).
pub(super) const NOTE_HEIGHT: f32 = 26.0;
/// Columns that say whether an object is well: they go last.
const HEALTH: [&str; 9] = [
    "Status",
    "State",
    "Health",
    "Phase",
    "Ready",
    "Endpoints",
    "Rollout",
    "Result",
    "Sync",
];

/// The order the columns after `name` go in, the right-most first: the ones in [`HEALTH`], which go
/// last, and the others.
fn drop_order(columns: &[Column], name: usize) -> (Vec<usize>, Vec<usize>) {
    (0..columns.len())
        .rev()
        .filter(|index| *index > name)
        .partition(|index| {
            columns
                .get(*index)
                .is_some_and(|c| HEALTH.contains(&c.title))
        })
}

/// The headings of the columns `hidden` names (a column of buttons has none: the pane has the
/// buttons).
fn titles(columns: &[Column], hidden: &[usize]) -> Vec<&'static str> {
    let hidden = hidden.iter().filter_map(|index| columns.get(*index));
    hidden
        .map(|column| column.title)
        .filter(|title| !title.is_empty())
        .collect()
}

/// Says how many columns are hidden, and which on hover.
fn note(ui: &mut Ui, theme: &Theme, hidden: &[&str]) {
    let words = match hidden.len() {
        1 => "1 column hidden".to_owned(),
        n => format!("{n} columns hidden"),
    };
    let text = RichText::new(words).size(12.0).color(theme.palette.ink_3);
    ui.add(Label::new(text).selectable(false))
        .on_hover_text(format!(
            "{}. Close the pane or make it narrower to see them.",
            hidden.join(", ")
        ));
}

/// Fits the columns of a small table to `width`. The first column that is not a state names the
/// row: it stays, and gives way when the table is too narrow. Returns the headings that went, for
/// [`hidden_note`].
pub(super) fn fit_small(columns: &mut [Column], width: f32) -> Vec<&'static str> {
    let least = |c: &Column| c.width.unwrap_or(SMALL_LEAST);
    if columns.iter().map(least).sum::<f32>() <= width {
        for column in columns.iter_mut().filter(|c| c.width.is_none()) {
            column.min_width = SMALL_LEAST;
        }
        return Vec::new();
    }
    let name = columns.iter().position(|c| !HEALTH.contains(&c.title));
    let name = name.unwrap_or(0);
    // The flexible columns go first, as the name takes what is left.
    let flexible = |i: &usize| columns.get(*i).is_some_and(|c| c.width.is_none());
    let health = |i: &usize| columns.get(*i).is_some_and(|c| HEALTH.contains(&c.title));
    let mut order: Vec<usize> = (0..columns.len()).rev().filter(|i| *i != name).collect();
    order.sort_by_key(|i| (!flexible(i), health(i)));
    let mut hidden = Vec::new();
    if let Some(column) = columns.get_mut(name) {
        column.width = None;
        column.min_width = NAME_LEAST;
    }
    for index in order {
        let fits = columns
            .iter()
            .filter(|c| c.enabled)
            .map(|c| c.width.unwrap_or(c.min_width))
            .sum::<f32>()
            <= width;
        let Some(column) = columns.get_mut(index) else {
            continue;
        };
        if column.width.is_none() || !fits {
            column.enabled = false;
            hidden.push(index);
        }
    }
    titles(columns, &hidden)
}

/// The line under a small table that has hidden columns.
pub(super) fn hidden_note(ui: &mut Ui, theme: &Theme, hidden: &[&str]) {
    if !hidden.is_empty() {
        note(ui, theme, hidden);
    }
}

/// Turns off what does not fit `width`; returns the headings that went. The name and what is left
/// of it (a tick box) never go.
fn fit(columns: &mut [Column], width: f32) -> Vec<&'static str> {
    let name = columns.iter().position(|c| c.width.is_none()).unwrap_or(0);
    let (health, rest) = drop_order(columns, name);
    let mut hidden = Vec::new();
    for (order, least) in [(rest, NAME_ROOM), (health, NAME_LEAST)] {
        if let Some(column) = columns.get_mut(name) {
            column.min_width = least;
        }
        hidden.extend(drop_by_priority(columns, &order, width));
    }
    titles(columns, &hidden)
}

/// Fits `columns` to the room in `ui`, and draws the line that says how many are hidden at the
/// bottom of it. Call just before the table is drawn.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn fit_columns(ui: &mut Ui, theme: &Theme, columns: &mut [Column]) {
    let hidden = fit(columns, ui.available_width());
    if hidden.is_empty() {
        return;
    }
    let room = ui.available_rect_before_wrap();
    let line = Rect::from_min_max(room.left_bottom() - vec2(0.0, NOTE_HEIGHT), room.max);
    let mut under = ui.new_child(
        UiBuilder::new()
            .max_rect(line.shrink2(vec2(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    note(&mut under, theme, &hidden);
    ui.set_max_height(room.height() - NOTE_HEIGHT);
    // egui puts the cursor back to the top of `ui` when it sets the height.
    let above = room.top() - ui.spacing().item_spacing.y;
    ui.advance_cursor_after_rect(Rect::from_min_size(pos2(room.left(), above), Vec2::ZERO));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(title: &'static str, width: Option<f32>) -> Column {
        Column {
            title,
            width,
            min_width: 100.0,
            right: false,
            enabled: true,
            optional: false,
        }
    }

    fn columns() -> [Column; 5] {
        [
            column("", Some(30.0)),
            column("Name", None),
            column("Status", Some(100.0)),
            column("Chart", Some(100.0)),
            column("Age", Some(50.0)),
        ]
    }

    // provenance: derived from the owner's request 2026-12-05 (the name stays readable, columns
    // of lower priority hide first). 30 + 200 + 100 + 100 + 50
    // is 480 points for all five.
    #[test]
    fn the_status_goes_last_and_the_name_and_tick_box_stay() {
        assert_eq!(fit(&mut columns(), 480.0), Vec::<&str>::new());
        assert_eq!(fit(&mut columns(), 479.0), ["Age"]);
        assert_eq!(fit(&mut columns(), 429.0), ["Age", "Chart"]);
        // The status keeps its place by taking room from the name: 30 + 160 + 100.
        assert_eq!(fit(&mut columns(), 290.0), ["Age", "Chart"]);
        assert_eq!(fit(&mut columns(), 289.0), ["Age", "Chart", "Status"]);
        let mut left = columns();
        fit(&mut left, 10.0);
        assert!(left[0].enabled && left[1].enabled);
    }

    // derived: what a screen draws above its table (a banner) is not drawn over.
    #[test]
    fn the_table_starts_under_what_was_drawn_before_it() {
        let moved = std::rc::Rc::new(std::cell::Cell::new(f32::NAN));
        let seen = moved.clone();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(300.0, 400.0))
            .build_ui(move |ui| {
                ui.label("above");
                let top = ui.cursor().top();
                fit_columns(ui, &Theme::light(), &mut columns());
                seen.set(ui.cursor().top() - top);
            });
        h.run_steps(2);
        assert!(moved.get().abs() < 0.5, "{}", moved.get());
    }

    // derived: "Needs attention" beside a pane must still say which object: its reason goes, then
    // the object's name takes the room the state leaves.
    #[test]
    fn a_small_table_keeps_the_column_that_names_the_row() {
        let table = || {
            [
                column("State", Some(100.0)),
                column("Object", Some(280.0)),
                column("Why", None),
            ]
        };
        assert_eq!(fit_small(&mut table(), 500.0), Vec::<&str>::new());
        let mut narrow = table();
        assert_eq!(fit_small(&mut narrow, 340.0), ["Why"]);
        assert!(narrow[0].enabled && narrow[1].enabled);
        assert!(narrow[1].width.is_none());
    }
}
