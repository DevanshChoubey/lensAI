//! Two Secrets compared by key name and size (Decision 3, rule D7): a verdict per key and the
//! value sizes in bytes. No value is part of the answer, so none can be drawn.

use super::line;
use crate::screens::checks_ui::LineTone;
use crate::screens::pill::{PillTone, pill};
use crate::theme::Theme;
use egui::{RichText, Ui};
use kubecortex_core::compare::{KeyVerdict, SecretComparison};
use kubecortex_core::sanitize_log_text;

fn verdict(v: KeyVerdict) -> (&'static str, PillTone) {
    match v {
        KeyVerdict::Added => ("Added", PillTone::Ok),
        KeyVerdict::Removed => ("Removed", PillTone::Bad),
        KeyVerdict::Changed => ("Changed", PillTone::Warn),
        KeyVerdict::Same => ("Same", PillTone::Idle),
    }
}

/// Draws the key table.
pub(super) fn show(ui: &mut Ui, theme: &Theme, c: &SecretComparison, (a, b): &(String, String)) {
    let p = theme.palette;
    line(
        ui,
        theme,
        LineTone::Info,
        egui_phosphor::regular::LOCK_SIMPLE,
        &format!(
            "Key names and sizes only. Values were compared where they were read, to tell which keys changed, and are not shown or kept. {} added, {} removed, {} changed, {} the same.",
            c.count(KeyVerdict::Added),
            c.count(KeyVerdict::Removed),
            c.count(KeyVerdict::Changed),
            c.count(KeyVerdict::Same),
        ),
    );
    ui.add_space(8.0);
    egui::Grid::new("compare-secret-keys")
        .num_columns(4)
        .spacing([24.0, 8.0])
        .striped(true)
        .show(ui, |ui| {
            for head in ["Key", a.as_str(), b.as_str(), "Result"] {
                ui.label(RichText::new(head).size(12.0).color(p.ink_3));
            }
            ui.end_row();
            let size = |n: Option<u64>| {
                n.map_or_else(|| "not present".to_owned(), |n| format!("{n} bytes"))
            };
            for k in &c.keys {
                ui.label(
                    RichText::new(sanitize_log_text(k.name.clone()))
                        .monospace()
                        .color(p.ink),
                );
                ui.label(RichText::new(size(k.a_bytes)).monospace().color(p.ink_2));
                ui.label(RichText::new(size(k.b_bytes)).monospace().color(p.ink_2));
                let (label, tone) = verdict(k.verdict);
                pill(ui, &p, tone, label);
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    ui.label(
        RichText::new(
            "A key can be changed with the same size, and a different size always means changed. Type, labels and annotations are not compared here. To read one value, reveal that key in the Secret's own pane.",
        )
        .size(12.0)
        .color(p.ink_3),
    );
}
