//! The Pods list's checkbox column, "Delete selected" and Columns button (the mock's `podChk`,
//! `podChkAll`, `colToggle` and the `bulk-delete` confirmation).
//!
//! Wave 19: the bulk bar ("N selected · Delete N pods… · Clear") appears only once a row is ticked
//! (U10), a protected context has no tick column and no bulk button, and "N columns hidden"
//! sits by Columns (U1).
//!
//! Ticking a box never opens the pane and never selects the row. "Delete selected" asks once per
//! ticked pod, each time through the normal confirmation bound to that pod; Cancel stops the
//! rest and leaves the pods not yet confirmed ticked (rule A4: one confirmation per object).

use crate::theme::{self, Theme};
use crate::tick::tick;
use egui::{Align, Layout, RichText, Ui, WidgetInfo, WidgetType};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::SystemTime;

/// A pod as (namespace, name).
pub(super) type PodKey = (String, String);

/// The optional columns the Columns button offers, as (column index, label).
pub(super) const OPTIONAL: [(usize, &str); 4] = [
    (super::CPU, "CPU"),
    (super::MEMORY, "Memory"),
    (super::NODE, "Node"),
    (super::AGE, "Age"),
];

/// What the checkbox column, the Columns popover and the delete queue remember.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent one-shot flags (delete, compare, popover, first read), each set and taken by its own button"
)]
pub(in crate::screens) struct Bulk {
    /// The ticked pods.
    pub(super) ticked: BTreeSet<PodKey>,
    /// Optional columns the user turned off.
    pub(super) hidden: BTreeSet<usize>,
    /// The widths the user gave the columns.
    pub(in crate::screens) widths: super::widths::Widths,
    /// Whether the Columns popover is open.
    pub(super) cols_open: bool,
    /// "Delete selected" was pressed; the app turns it into the queue.
    requested: bool,
    /// "Compare" was pressed; the app opens Compare with the two ticked pods, or says why not.
    compare: bool,
    /// Pods still to ask about.
    queue: VecDeque<PodKey>,
    /// The pod whose confirmation is open now.
    asked: Option<PodKey>,
    /// Why the open context does not offer a pod delete (the production gate's words, rule
    /// A11), set by the app each frame; `None` when it does.
    refused: Option<String>,
    /// Pods whose delete was confirmed, and when the list first saw it: they stay in the list,
    /// struck through, until the watch removes them (U31). `None` until the next draw stamps it
    /// with the injected clock.
    sent: BTreeMap<PodKey, Option<SystemTime>>,
    /// Whether the open context ever answered a read; says which words a failed read gets (U14).
    read_once: bool,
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
        if done {
            // A delete confirmed from here or from the pod's own pane is sent now (U31).
            self.sent.entry(pod.clone()).or_insert(None);
        }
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

    /// "Compare" was pressed since the last call: the two ticked pods, or how many are ticked
    /// when that is not two (the app explains it in a toast; the button is never greyed).
    pub(in crate::screens) fn take_compare(&mut self) -> Option<Result<(PodKey, PodKey), usize>> {
        if !std::mem::take(&mut self.compare) {
            return None;
        }
        let mut ticked = self.ticked.iter();
        match (ticked.next(), ticked.next(), ticked.next()) {
            (Some(a), Some(b), None) => Some(Ok((a.clone(), b.clone()))),
            _ => Some(Err(self.ticked.len())),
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

    /// Notes that a read was answered in this context.
    pub(super) fn mark_read(&mut self) {
        self.read_once = true;
    }

    /// Whether this context ever answered a read.
    pub(super) fn read_once(&self) -> bool {
        self.read_once
    }

    /// Stamps the deletes sent since the last draw with `now`, and forgets those the watch has
    /// removed (their pod is not among `rows`).
    pub(super) fn settle_sent<'a>(
        &mut self,
        now: SystemTime,
        rows: impl Iterator<Item = &'a PodKey>,
    ) {
        let present: BTreeSet<&PodKey> = rows.collect();
        self.sent.retain(|key, _| present.contains(key));
        for at in self.sent.values_mut() {
            at.get_or_insert(now);
        }
    }

    /// When the delete of `pod` was sent, if it was and the watch has not removed the pod yet.
    pub(super) fn sent_at(&self, pod: &PodKey) -> Option<SystemTime> {
        self.sent.get(pod).copied().flatten()
    }

    /// Forgets everything about ticks and the queue (another context is open).
    pub(in crate::screens) fn clear(&mut self) {
        self.sent.clear();
        self.read_once = false;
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

/// The toolbar: Columns, "N columns hidden" and, once a pod is ticked, the bulk bar. Pressing
/// "Delete N pods…" is recorded in `bulk`; the app asks the confirmations. `wide`: right-aligned
/// on the filter's row (Columns rightmost); otherwise left-aligned on a row of their own.
/// `hidden_for_width` names the columns the window is too narrow for.
pub(super) fn toolbar(
    ui: &mut Ui,
    theme: &Theme,
    bulk: &mut Bulk,
    wide: bool,
    hidden_for_width: &[&str],
) {
    let layout = if wide {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.with_layout(layout, |ui| {
        let columns = columns_button(ui, bulk);
        hidden_chip(ui, theme, bulk, hidden_for_width);
        if bulk.refused.is_none() && !bulk.ticked.is_empty() {
            bulk_bar(ui, theme, bulk);
        }
        if bulk.cols_open {
            popover(ui, theme, bulk, &columns, wide, hidden_for_width);
        }
    });
}

/// "N columns hidden": opens Columns, which says which (U1).
fn hidden_chip(ui: &mut Ui, theme: &Theme, bulk: &mut Bulk, hidden: &[&str]) {
    if hidden.is_empty() {
        return;
    }
    let p = theme.palette;
    let words = match hidden.len() {
        1 => "1 column hidden".to_owned(),
        n => format!("{n} columns hidden"),
    };
    let chip = ui
        .add(egui::Button::new(RichText::new(words.clone()).size(12.0).color(p.ink_2)).frame(false))
        .on_hover_text("Hidden because the window is too narrow. Opens Columns.");
    chip.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words.clone()));
    if chip.clicked() {
        bulk.cols_open = true;
    }
}

/// "N selected · Delete N pods… · Clear" (U10), drawn only while something is ticked and the
/// context allows a delete.
fn bulk_bar(ui: &mut Ui, theme: &Theme, bulk: &mut Bulk) {
    let p = theme.palette;
    let count = bulk.ticked.len();
    let pods = if count == 1 { "pod" } else { "pods" };
    // Right to left in the wide row: Clear is drawn first so the bar reads in order.
    let right_to_left = ui.layout().main_dir() == egui::Direction::RightToLeft;
    let clear = |ui: &mut Ui, bulk: &mut Bulk| {
        let r = ui.add(egui::Button::new(RichText::new("Clear").color(p.ink_2)).frame(false));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear selection"));
        if r.clicked() {
            bulk.ticked.clear();
        }
    };
    let delete = |ui: &mut Ui, bulk: &mut Bulk| {
        let word = format!("{}  Delete {count} {pods}\u{2026}", theme::icons::TRASH);
        let r = ui
            .add(egui::Button::new(RichText::new(word).color(p.bad)))
            .on_hover_text("Each selected pod asks for its own confirmation");
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Delete selected"));
        if r.clicked() {
            bulk.requested = true;
        }
    };
    let compare = |ui: &mut Ui, bulk: &mut Bulk| {
        let word = format!("{}  Compare", egui_phosphor::regular::GIT_DIFF);
        let r = ui
            .add(egui::Button::new(RichText::new(word).color(p.ink)))
            .on_hover_text("Tick exactly two pods to compare them side by side");
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Compare selected"));
        if r.clicked() {
            bulk.compare = true;
        }
    };
    let said = |ui: &mut Ui| {
        ui.label(
            RichText::new(format!("{count} selected"))
                .size(12.0)
                .color(p.ink_2),
        );
    };
    if right_to_left {
        clear(ui, bulk);
        delete(ui, bulk);
        compare(ui, bulk);
        said(ui);
    } else {
        said(ui);
        compare(ui, bulk);
        delete(ui, bulk);
        clear(ui, bulk);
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
fn popover(
    ui: &Ui,
    theme: &Theme,
    bulk: &mut Bulk,
    anchor: &egui::Response,
    wide: bool,
    hidden_for_width: &[&str],
) {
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
                    if !hidden_for_width.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Hidden for width: {}",
                                hidden_for_width.join(", ")
                            ))
                            .size(11.0)
                            .color(p.warn),
                        );
                    }
                    for (index, label) in OPTIONAL {
                        let shown = !bulk.hidden.contains(&index);
                        if tick(ui, &p, shown, label) {
                            if shown {
                                bulk.hidden.insert(index);
                            } else {
                                bulk.hidden.remove(&index);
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
