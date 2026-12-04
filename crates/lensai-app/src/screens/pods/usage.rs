//! The CPU and Memory columns (Wave 24): the metrics server's plain figures. A pod without one
//! shows a dash with its reason on hover, never a zero (rule A1).

use super::super::table::Sort;
use super::super::text_cell_response;
use super::{CPU, MEMORY};
use crate::theme::Theme;
use egui::{CornerRadius, Frame, Margin, RichText, Ui};
use lensai_api::{NoUsage, PodsUsage, size_words};
use lensai_core::PodRow;
use std::cmp::Ordering;

/// The figure a column shows for `pod`, as a number to sort by.
fn figure(usage: Option<&PodsUsage>, pod: &PodRow, column: usize) -> Option<u64> {
    let usage = usage?.of(pod).ok()?;
    Some(if column == CPU {
        usage.cpu_millis
    } else {
        usage.memory_bytes
    })
}

/// Orders by CPU or memory. A pod whose figure is not known is last, whichever way it runs.
pub(super) fn sort(shown: &mut [&PodRow], sort: Sort, usage: Option<&PodsUsage>) {
    if sort.column != CPU && sort.column != MEMORY {
        return;
    }
    let key = |pod: &PodRow| figure(usage, pod, sort.column);
    shown.sort_by(|a, b| match (key(a), key(b)) {
        (Some(a), Some(b)) if sort.descending => b.cmp(&a),
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
}

/// Why there is no figure.
fn reason(why: &NoUsage) -> String {
    match why {
        NoUsage::NoMetricsServer => "No metrics server".to_owned(),
        NoUsage::NoAccess => "No access".to_owned(),
        NoUsage::NotRunning => "Not running, so not sampled".to_owned(),
        NoUsage::NotSampled => "Not sampled yet".to_owned(),
        NoUsage::Failed(message) => format!("Could not be read: {message}"),
    }
}

/// One cell of either column.
pub(super) fn cell(
    ui: &mut Ui,
    theme: &Theme,
    usage: Option<&PodsUsage>,
    (pod, column): (&PodRow, usize),
) {
    let p = theme.palette;
    let words = match usage.map(|usage| usage.of(pod)) {
        Some(Ok(usage)) if column == CPU => Ok(format!("{}m", usage.cpu_millis)),
        Some(Ok(usage)) => Ok(size_words(usage.memory_bytes)),
        Some(Err(why)) => Err(reason(&why)),
        None => Err("Reading it".to_owned()),
    };
    match words {
        Ok(words) => {
            text_cell_response(ui, RichText::new(words).color(p.ink));
        }
        Err(why) => {
            text_cell_response(ui, RichText::new("\u{2013}").color(p.ink_3)).on_hover_text(why);
        }
    }
}

/// Says why no pod has a figure, when none has.
pub(super) fn note(ui: &mut Ui, theme: &Theme, usage: Option<&PodsUsage>) {
    let words = match usage.and_then(PodsUsage::nothing) {
        Some(NoUsage::NoMetricsServer) => Some(
            "This cluster has no metrics server, so CPU and memory are unknown. They are not zero."
                .to_owned(),
        ),
        Some(NoUsage::NoAccess) => Some(
            "Your account cannot read pod metrics (pods.metrics.k8s.io, list), so CPU and memory \
             are unknown."
                .to_owned(),
        ),
        Some(NoUsage::Failed(why)) => Some(format!(
            "CPU and memory could not be read, so they are unknown: {why}"
        )),
        Some(NoUsage::NotRunning | NoUsage::NotSampled) | None => None,
    };
    under_list(ui, theme, words);
}

/// A note under the list that is drawn after it. It comes later than the rows, so it must neither
/// move them nor change their ids: a press would end on another row or header.
fn under_list(ui: &mut Ui, theme: &Theme, words: Option<String>) {
    let Some(words) = words else {
        // What a panel takes.
        ui.skip_ahead_auto_ids(1);
        return;
    };
    let p = theme.palette;
    let frame = Frame::new()
        .fill(p.sheet_2)
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(12, 7))
        .outer_margin(Margin::symmetric(0, 10));
    egui::Panel::bottom("pods-usage-note")
        .frame(frame)
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            let text = RichText::new(words).size(12.5).color(p.ink_2);
            ui.add(egui::Label::new(text).wrap());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: a press belongs to the widget whose id it began on, so the note may not shift ids
    // (it once made a click on Status sort by Namespace).
    #[test]
    fn the_note_moves_no_row_and_changes_no_id() {
        let next = |words: Option<&str>| {
            let next = std::cell::Cell::new(None);
            egui::__run_test_ui(|ui| {
                under_list(ui, &Theme::dark(), words.map(str::to_owned));
                next.set(Some((ui.next_auto_id(), ui.cursor().min)));
            });
            next.get().expect("the frame ran")
        };
        assert_eq!(next(Some("No metrics server")), next(None));
    }
}
