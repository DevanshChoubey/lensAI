//! A list's table beside an open side pane (`list25` in `design/mock/index.html`, Wave 25): the
//! name stays readable, whole columns go until the rest fit, and a line under the table says how
//! many went. No cell is cut.

use super::table::{Column, drop_by_priority};
use crate::theme::Theme;
use egui::{Align, Label, Layout, Rect, RichText, Ui, UiBuilder, vec2};

/// The least the name column keeps beside a pane.
const NAME_ROOM: f32 = 200.0;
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

/// The order columns go in: the right-most first, the ones in [`HEALTH`] after all others. The
/// name and what is left of it (a tick box) never go.
fn drop_order(columns: &[Column]) -> Vec<usize> {
    let name = columns.iter().position(|c| c.width.is_none()).unwrap_or(0);
    let (health, rest): (Vec<usize>, Vec<usize>) = (0..columns.len())
        .rev()
        .filter(|index| *index > name)
        .partition(|index| {
            columns
                .get(*index)
                .is_some_and(|c| HEALTH.contains(&c.title))
        });
    rest.into_iter().chain(health).collect()
}

/// Turns off what does not fit `width`; returns the headings that went (a column of buttons has
/// none: the pane has the buttons).
fn fit(columns: &mut [Column], width: f32) -> Vec<&'static str> {
    for column in columns.iter_mut().filter(|c| c.width.is_none()) {
        column.min_width = column.min_width.max(NAME_ROOM);
    }
    let order = drop_order(columns);
    drop_by_priority(columns, &order, width)
        .iter()
        .filter_map(|index| columns.get(*index))
        .map(|column| column.title)
        .filter(|title| !title.is_empty())
        .collect()
}

/// Fits `columns` to the room in `ui`, and draws the line that says how many are hidden at the
/// bottom of it. Call just before the table is drawn.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn fit_columns(ui: &mut Ui, theme: &Theme, columns: &mut [Column]) {
    let hidden = fit(columns, ui.available_width());
    if hidden.is_empty() {
        return;
    }
    let words = match hidden.len() {
        1 => "1 column hidden".to_owned(),
        n => format!("{n} columns hidden"),
    };
    let room = ui.available_rect_before_wrap();
    let line = Rect::from_min_max(room.left_bottom() - vec2(0.0, NOTE_HEIGHT), room.max);
    let text = RichText::new(words).size(12.0).color(theme.palette.ink_3);
    let mut note = ui.new_child(
        UiBuilder::new()
            .max_rect(line.shrink2(vec2(10.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    note.add(Label::new(text).selectable(false))
        .on_hover_text(format!(
            "{}. Close the pane or make it narrower to see them.",
            hidden.join(", ")
        ));
    ui.set_max_height(room.height() - NOTE_HEIGHT);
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
        assert_eq!(fit(&mut columns(), 329.0), ["Age", "Chart", "Status"]);
        let mut left = columns();
        fit(&mut left, 10.0);
        assert!(left[0].enabled && left[1].enabled);
    }
}
