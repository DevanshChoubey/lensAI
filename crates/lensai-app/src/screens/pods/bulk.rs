//! The Pods list's checkbox column, "Delete selected" and Columns button (the mock's `podChk`,
//! `podChkAll`, `colToggle` and the `bulk-delete` confirmation).
//!
//! Ticking a box never opens the pane and never selects the row. "Delete selected" asks once per
//! ticked pod, each time through the normal confirmation bound to that pod; Cancel stops the
//! rest and leaves the pods not yet confirmed ticked (rule A4: one confirmation per object).

use crate::theme::{self, Theme};
use egui::{Align, Layout, RichText, Ui, WidgetInfo, WidgetType};
use std::collections::{BTreeSet, VecDeque};

/// A pod as (namespace, name).
pub(super) type PodKey = (String, String);

/// The optional columns the Columns button offers, as (column index, label).
pub(super) const OPTIONAL: [(usize, &str); 2] = [(super::NODE, "Node"), (super::AGE, "Age")];

/// What the checkbox column, the Columns popover and the delete queue remember.
#[derive(Debug, Clone, Default)]
pub(in crate::screens) struct Bulk {
    /// The ticked pods.
    pub(super) ticked: BTreeSet<PodKey>,
    /// Optional columns the user turned off.
    pub(super) hidden: BTreeSet<usize>,
    /// Whether the Columns popover is open.
    pub(super) cols_open: bool,
    /// "Delete selected" was pressed; the app turns it into the queue.
    requested: bool,
    /// Pods still to ask about.
    queue: VecDeque<PodKey>,
    /// The pod whose confirmation is open now.
    asked: Option<PodKey>,
    /// Why the open context does not offer a pod delete (the production gate's words, rule
    /// A11), set by the app each frame; `None` when it does.
    refused: Option<String>,
}

impl Bulk {
    /// The next pod to open a confirmation for, once "Delete selected" was pressed and while no
    /// earlier one is still open. `None` when there is nothing to ask.
    pub(in crate::screens) fn next(&mut self) -> Option<PodKey> {
        if self.refused.is_some() {
            self.requested = false;
            self.queue.clear();
            return None;
        }
        if std::mem::take(&mut self.requested) {
            self.queue = self.ticked.iter().cloned().collect();
            self.asked = None;
        }
        if self.asked.is_some() {
            return None;
        }
        let next = self.queue.pop_front()?;
        self.asked = Some(next.clone());
        Some(next)
    }

    /// The confirmation for `pod` closed. If it was the one asked for: confirmed pods are
    /// unticked; a cancel stops the rest, which stay ticked.
    pub(in crate::screens) fn ended(&mut self, pod: &PodKey, done: bool) {
        if self.asked.as_ref() != Some(pod) {
            return;
        }
        self.asked = None;
        if done {
            self.ticked.remove(pod);
        } else {
            self.queue.clear();
        }
    }

    /// Sets why the open context does not offer a pod delete, or `None` when it does.
    pub(in crate::screens) fn set_refused(&mut self, reason: Option<String>) {
        self.refused = reason;
    }

    /// Why "Delete selected" is off whatever is ticked, if it is.
    pub(super) fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Forgets everything about ticks and the queue (another context is open).
    pub(in crate::screens) fn clear(&mut self) {
        self.ticked.clear();
        self.queue.clear();
        self.asked = None;
        self.requested = false;
    }

    /// Drops ticks of pods that are not among `rows` (gone, or out of the scope).
    pub(super) fn retain_existing<'a>(&mut self, mut rows: impl Iterator<Item = &'a PodKey>) {
        let present: BTreeSet<&PodKey> = rows.by_ref().collect();
        self.ticked.retain(|k| present.contains(k));
    }

    /// Ticks every pod of `shown`, or unticks them when all are ticked already.
    pub(super) fn toggle_all(&mut self, shown: &[PodKey]) {
        if shown.iter().all(|k| self.ticked.contains(k)) {
            for k in shown {
                self.ticked.remove(k);
            }
        } else {
            self.ticked.extend(shown.iter().cloned());
        }
    }
}

/// The Columns and Delete selected buttons. Pressing "Delete selected" is recorded in `bulk`; the
/// app asks the confirmations. `wide`: right-aligned on the filter's row (the mock's order,
/// Columns then Delete); otherwise left-aligned on a row of their own.
pub(super) fn toolbar(ui: &mut Ui, theme: &Theme, bulk: &mut Bulk, wide: bool) {
    let layout = if wide {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.with_layout(layout, |ui| {
        let columns = if wide {
            delete_button(ui, theme, bulk);
            columns_button(ui, bulk)
        } else {
            let columns = columns_button(ui, bulk);
            delete_button(ui, theme, bulk);
            columns
        };
        if bulk.cols_open {
            popover(ui, theme, bulk, &columns, wide);
        }
    });
}

fn delete_button(ui: &mut Ui, theme: &Theme, bulk: &mut Bulk) {
    let p = theme.palette;
    let count = bulk.ticked.len();
    let refused = bulk.refused.clone();
    let enabled = count > 0 && refused.is_none();
    let word = if count > 0 {
        format!("{}  Delete selected ({count})", theme::icons::TRASH)
    } else {
        format!("{}  Delete selected", theme::icons::TRASH)
    };
    let colour = if enabled { p.bad } else { p.ink_3 };
    let hover = match &refused {
        Some(reason) => reason.as_str(),
        None if enabled => "Each selected pod asks for its own confirmation",
        None => "Tick pods to delete them",
    };
    let response = ui
        .add_enabled(
            enabled,
            egui::Button::new(RichText::new(word).color(colour)),
        )
        .on_hover_text(hover)
        .on_disabled_hover_text(hover);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, "Delete selected"));
    if response.clicked() {
        bulk.requested = true;
    }
}

fn columns_button(ui: &mut Ui, bulk: &mut Bulk) -> egui::Response {
    let columns = ui.add(egui::Button::new(format!(
        "{}  Columns",
        egui_phosphor::regular::COLUMNS
    )));
    columns.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Columns"));
    if columns.clicked() {
        bulk.cols_open = !bulk.cols_open;
    }
    columns
}

/// The "Show columns" popover under the Columns button; a click elsewhere closes it.
fn popover(ui: &Ui, theme: &Theme, bulk: &mut Bulk, anchor: &egui::Response, wide: bool) {
    let p = theme.palette;
    let area = egui::Area::new(egui::Id::new("pods-columns-popover"))
        .order(egui::Order::Foreground)
        .pivot(if wide {
            egui::Align2::RIGHT_TOP
        } else {
            egui::Align2::LEFT_TOP
        })
        .fixed_pos(
            if wide {
                anchor.rect.right_bottom()
            } else {
                anchor.rect.left_bottom()
            } + egui::vec2(0.0, 4.0),
        )
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.sheet)
                .stroke(egui::Stroke::new(1.0, p.line_2))
                .corner_radius(egui::CornerRadius::same(theme.radii.m))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(164.0);
                    ui.label(RichText::new("Show columns").size(11.0).color(p.ink_3));
                    for (index, label) in OPTIONAL {
                        let mut shown = !bulk.hidden.contains(&index);
                        if ui.checkbox(&mut shown, label).changed() {
                            if shown {
                                bulk.hidden.remove(&index);
                            } else {
                                bulk.hidden.insert(index);
                            }
                        }
                    }
                });
        });
    let clicked_away = ui.input(|i| i.pointer.any_click())
        && !anchor.clicked()
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|at| !area.response.rect.contains(at));
    if clicked_away {
        bulk.cols_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> PodKey {
        ("payments".to_owned(), name.to_owned())
    }

    fn two_ticked() -> Bulk {
        let mut bulk = Bulk::default();
        bulk.ticked.insert(key("a"));
        bulk.ticked.insert(key("b"));
        bulk.requested = true;
        bulk
    }

    // derived: the mock's `bulk-delete` handler (design/mock/index.html, `case "confirm"`): each
    // ticked pod gets its own confirmation; a confirmed one is unticked and the next one opens.
    #[test]
    fn each_ticked_pod_is_asked_in_turn_and_a_confirmed_one_is_unticked() {
        let mut bulk = two_ticked();
        assert_eq!(bulk.next(), Some(key("a")));
        assert_eq!(bulk.next(), None, "the second waits for the first to close");
        bulk.ended(&key("a"), true);
        assert!(!bulk.ticked.contains(&key("a")));
        assert_eq!(bulk.next(), Some(key("b")));
        bulk.ended(&key("b"), true);
        assert!(bulk.ticked.is_empty());
        assert_eq!(bulk.next(), None);
    }

    // derived: design/mock/NOTES.md, Pods checkboxes: Cancel stops the rest and the pods not yet
    // confirmed stay ticked.
    #[test]
    fn cancel_stops_the_rest_and_leaves_the_unconfirmed_pods_ticked() {
        let mut bulk = two_ticked();
        assert_eq!(bulk.next(), Some(key("a")));
        bulk.ended(&key("a"), false);
        assert_eq!(bulk.next(), None);
        assert_eq!(bulk.ticked.len(), 2);
    }

    // derived: an unrelated close (the detail's own Delete) must not disturb the queue.
    #[test]
    fn a_close_for_a_pod_that_was_not_asked_about_changes_nothing() {
        let mut bulk = two_ticked();
        assert_eq!(bulk.next(), Some(key("a")));
        bulk.ended(&key("b"), false);
        assert_eq!(bulk.ticked.len(), 2);
        bulk.ended(&key("a"), true);
        assert_eq!(bulk.next(), Some(key("b")));
    }

    // derived: the mock's `podChkAll`: all shown ticked becomes none, otherwise all.
    #[test]
    fn select_all_ticks_everything_shown_and_clears_when_all_are_ticked() {
        let mut bulk = Bulk::default();
        let shown = [key("a"), key("b")];
        bulk.ticked.insert(key("a"));
        bulk.toggle_all(&shown);
        assert_eq!(bulk.ticked.len(), 2);
        bulk.toggle_all(&shown);
        assert!(bulk.ticked.is_empty());
    }

    #[test]
    fn ticks_of_pods_that_are_gone_are_dropped() {
        let mut bulk = two_ticked();
        let rows = [key("b")];
        bulk.retain_existing(rows.iter());
        assert_eq!(bulk.ticked.len(), 1);
        assert!(bulk.ticked.contains(&key("b")));
    }
}
