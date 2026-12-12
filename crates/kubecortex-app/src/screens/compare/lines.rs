//! Two objects lined up: the controls, the summary lines and the side-by-side lines.

use super::{State, line, seg};
use crate::screens::checks_ui::LineTone;
use crate::theme::Theme;
use egui::{
    Align2, Color32, FontId, RichText, ScrollArea, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};
use kubecortex_core::compare::{AlignedRow, NOISY_FIELDS, ObjectComparison, RowState};
use kubecortex_core::sanitize_log_text;

const ROW_HEIGHT: f32 = 20.0;
const NUMBER_WIDTH: f32 = 44.0;

/// Draws the controls, the summary and the lines.
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    state: &mut State,
    c: &ObjectComparison,
    (a_name, b_name): &(String, String),
) {
    let p = theme.palette;
    ui.horizontal(|ui| {
        let mut only = state.differences_only;
        if seg(
            ui,
            theme,
            "Lines shown",
            &mut only,
            &[(false, "All lines"), (true, "Differences only")],
        ) {
            state.differences_only = only;
        }
        let verb = if state.show_noisy { "Hide" } else { "Show" };
        let icon = if state.show_noisy {
            egui_phosphor::regular::EYE_SLASH
        } else {
            egui_phosphor::regular::EYE
        };
        let button = egui::Button::new(format!("{icon} {verb} managed and noisy fields"))
            .selected(state.show_noisy);
        if ui.add(button).clicked() {
            state.show_noisy = !state.show_noisy;
        }
    });
    ui.add_space(6.0);
    let diffs = c.differing(state.show_noisy);
    let hidden = c.hidden();
    let tail = if state.show_noisy {
        String::new()
    } else {
        format!(" {hidden} lines are hidden.")
    };
    let text = if diffs == 0 {
        format!("No visible differences between {a_name} and {b_name}.{tail}")
    } else {
        format!(
            "{diffs} {} between {a_name} and {b_name}.{tail}",
            if diffs == 1 {
                "line differs"
            } else {
                "lines differ"
            }
        )
    };
    line(
        ui,
        theme,
        if diffs == 0 {
            LineTone::Ok
        } else {
            LineTone::Info
        },
        egui_phosphor::regular::GIT_DIFF,
        &text,
    );
    if !state.show_noisy {
        ui.add_space(4.0);
        let fields: Vec<&str> = NOISY_FIELDS
            .iter()
            .copied()
            .filter(|f| *f != "metadata.managedFields")
            .collect();
        line(
            ui,
            theme,
            LineTone::Info,
            egui_phosphor::regular::EYE_SLASH,
            &format!(
                "Hidden: {} and metadata.managedFields (which no YAML read here includes). They differ between any two objects and say little about intent.",
                fields.join(", ")
            ),
        );
    }
    ui.add_space(8.0);
    let rows = c.visible(state.show_noisy, state.differences_only);
    if rows.is_empty() {
        ui.label(RichText::new("No lines to show with these switches.").color(p.ink_3));
        return;
    }
    grid(ui, theme, &rows, (a_name, b_name));
}

fn tint(theme: &Theme, state: RowState, left: bool) -> Color32 {
    let p = theme.palette;
    match (state, left) {
        (RowState::Changed | RowState::Removed, true) => p.bad_soft,
        (RowState::Changed | RowState::Added, false) => p.ok_soft,
        (RowState::Same, _) | (RowState::Removed, false) | (RowState::Added, true) => {
            Color32::TRANSPARENT
        }
    }
}

fn word(state: RowState) -> &'static str {
    match state {
        RowState::Same => "same",
        RowState::Changed => "changed",
        RowState::Removed => "only in A",
        RowState::Added => "only in B",
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn headers(ui: &mut Ui, theme: &Theme, (a_name, b_name): (&str, &str), (half, width): (f32, f32)) {
    let p = theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (name, w) in [(a_name, half), (b_name, width - half)] {
            let (rect, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, p.sheet_2);
            ui.painter().text(
                rect.left_center() + vec2(10.0, 0.0),
                Align2::LEFT_CENTER,
                name,
                FontId::monospace(12.0),
                p.ink_2,
            );
        }
    });
}

/// What a screen reader says of one line: its state and both sides.
fn spoken(row: &AlignedRow) -> String {
    let side = |l: &Option<kubecortex_core::compare::CompareLine>| {
        l.as_ref().map_or("(none)".to_owned(), |l| {
            sanitize_log_text(l.text.trim().to_owned())
        })
    };
    format!(
        "{}: A {} | B {}",
        word(row.state),
        side(&row.a),
        side(&row.b)
    )
}

/// One side of one line: the fill, the line number and the text.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn cell(
    ui: &Ui,
    theme: &Theme,
    at: (egui::Rect, bool),
    (row, side, number): (
        &AlignedRow,
        &Option<kubecortex_core::compare::CompareLine>,
        Option<usize>,
    ),
) {
    let p = theme.palette;
    let (rect, is_left) = at;
    let fill = if side.is_some() {
        tint(theme, row.state, is_left)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if !is_left {
        ui.painter()
            .vline(rect.left(), rect.y_range(), Stroke::new(1.0, p.line));
    }
    if let (Some(l), Some(n)) = (side, number) {
        let painter = ui.painter().with_clip_rect(rect);
        painter.text(
            rect.left_center() + vec2(NUMBER_WIDTH - 8.0, 0.0),
            Align2::RIGHT_CENTER,
            n.to_string(),
            FontId::monospace(11.5),
            p.ink_3,
        );
        painter.text(
            rect.left_center() + vec2(NUMBER_WIDTH + 4.0, 0.0),
            Align2::LEFT_CENTER,
            sanitize_log_text(l.text.clone()),
            FontId::monospace(12.5),
            p.ink,
        );
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn grid(ui: &mut Ui, theme: &Theme, rows: &[&AlignedRow], names: (&str, &str)) {
    let width = ui.available_width();
    let half = (width / 2.0).floor();
    headers(ui, theme, names, (half, width));
    // Line numbers count the lines each side shows.
    let mut a_no = 0_usize;
    let mut b_no = 0_usize;
    let numbered: Vec<(Option<usize>, Option<usize>)> = rows
        .iter()
        .map(|r| {
            let a = r.a.as_ref().map(|_| {
                a_no += 1;
                a_no
            });
            let b = r.b.as_ref().map(|_| {
                b_no += 1;
                b_no
            });
            (a, b)
        })
        .collect();
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for i in range {
                let (Some(row), Some((an, bn))) = (rows.get(i), numbered.get(i)) else {
                    continue;
                };
                let (rect, response) =
                    ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
                let label = spoken(row);
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
                let left = egui::Rect::from_min_size(rect.min, vec2(half, ROW_HEIGHT));
                let right =
                    egui::Rect::from_min_max(egui::pos2(rect.min.x + half, rect.min.y), rect.max);
                cell(ui, theme, (left, true), (row, &row.a, *an));
                cell(ui, theme, (right, false), (row, &row.b, *bn));
            }
        });
}
