//! The notices of the Helm screen (`.notice` in `design/mock/index.html`): the banner a run
//! leaves (green when done, red when not), and the warning for release Secrets that did not
//! decode.

use super::words::{self, Banner, Mood};
use crate::theme::{self, Theme};
use egui::{Button, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::UnreadableRelease;

/// What colours a notice takes.
#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Ok,
    Warn,
    Bad,
}

/// A notice: the icon, a bold title, the words, and whatever `extra` draws under them (buttons).
pub(super) fn notice(
    ui: &mut Ui,
    theme: &Theme,
    kind: Kind,
    title: &str,
    text: &str,
    extra: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    let (ink, soft, icon) = match kind {
        Kind::Ok => (p.ok, p.ok_soft, egui_phosphor::regular::CHECK_CIRCLE),
        Kind::Warn => (p.warn, p.warn_soft, theme::icons::WARNING),
        Kind::Bad => (p.bad, p.bad_soft, theme::icons::WARNING),
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, ink.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(RichText::new(icon).size(18.0).color(ink));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new(title)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                    ui.add(egui::Label::new(RichText::new(text).color(p.ink)).wrap());
                    extra(ui);
                });
            });
        });
    ui.add_space(14.0);
}

/// The banner after a run, with Dismiss. `true` when it was dismissed.
pub(super) fn banner(ui: &mut Ui, theme: &Theme, banner: &Banner) -> bool {
    let kind = match banner.mood {
        Mood::Done => Kind::Ok,
        Mood::NotDone => Kind::Bad,
    };
    let mut dismissed = false;
    notice(ui, theme, kind, &banner.title, &banner.text, |ui| {
        dismissed = ui.add(Button::new("Dismiss")).clicked();
    });
    dismissed
}

/// "1 release could not be read" and one sentence per Secret, or nothing.
pub(super) fn unreadable(ui: &mut Ui, theme: &Theme, rows: &[UnreadableRelease]) {
    if rows.is_empty() {
        return;
    }
    let text = rows
        .iter()
        .map(|r| words::unreadable_line(&r.name, &r.namespace, r.revision))
        .collect::<Vec<_>>()
        .join(" ");
    notice(
        ui,
        theme,
        Kind::Warn,
        &words::unreadable_title(rows.len()),
        &text,
        |_| {},
    );
}
