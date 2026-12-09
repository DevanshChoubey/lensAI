//! The App log screen (`SCREENS.applog` in `design/mock/index.html`, Wave 36, rule F7): the lines
//! KubeCortex AI's own code logged this run, newest first, as time, source, level and message.
//!
//! - The lines are `Api::app_log`'s (rule C5): real `tracing` events at INFO and above, kept in
//!   memory only, masked with the pod-log rules before they were kept. The screen invents no
//!   line; a quiet run says so.
//! - The mock's closing sentence ("never records tokens, keys, secret values or object
//!   contents") is worded as what is true: lines are masked by a heuristic list, not a guarantee.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use super::Feeds;
use crate::shell::{ContentCtx, format_hms};
use crate::theme;
use egui::{Label, RichText, ScrollArea, Ui};
use kubecortex_api::applog::{LogLevel, LogLine};

/// Draws the App log body.
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    let zone = ctx.view.zone;
    let lines = feeds.api.app_log();
    ui.add_space(8.0);
    if lines.is_empty() {
        ui.label(RichText::new("Nothing has been logged in this run yet.").color(p.ink_2));
    } else {
        let height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let room = (ui.available_height() - 40.0).max(120.0);
        ScrollArea::vertical()
            .max_height(room)
            .auto_shrink([false, false])
            .show_rows(ui, height, lines.len(), |ui, range| {
                for line in lines.get(range).unwrap_or_default() {
                    row(ui, &p, line, &format_hms(line.at, zone));
                }
            });
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new(
            "Lines stay in memory for this run only. Each is masked with the same rules as pod logs before it is kept; that is a heuristic over a list of names, not a guarantee.",
        )
        .color(p.ink_3),
    );
}

fn row(ui: &mut Ui, p: &theme::Palette, line: &LogLine, time: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.label(RichText::new(time).monospace().color(p.ink_3));
        ui.add_sized(
            [150.0, 18.0],
            Label::new(RichText::new(&line.source).color(p.ink_3)).truncate(),
        );
        let tone = match line.level {
            LogLevel::Error => p.bad,
            LogLevel::Warn => p.warn,
            LogLevel::Info => p.ink_3,
        };
        ui.add_sized(
            [44.0, 18.0],
            Label::new(
                RichText::new(line.level.word())
                    .font(theme::semibold_font(12.0))
                    .color(tone),
            ),
        );
        ui.add(Label::new(RichText::new(&line.message).color(p.ink)).truncate());
    });
}
