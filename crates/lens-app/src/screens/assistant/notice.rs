//! The mock's `.notice` card, shared by the assistant panel, Settings and the lock screen: a
//! tinted box with a bold title and words under it.

use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// How a notice is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeTone {
    /// Something to know (`.notice`).
    Info,
    /// Something is missing or limited (`.notice.warn`).
    Warn,
    /// Something failed (`.notice.bad`).
    Bad,
}

/// Draws a notice. `extra` draws under the words, inside the box (a button).
pub(crate) fn notice(
    ui: &mut Ui,
    theme: &Theme,
    tone: NoticeTone,
    title: &str,
    body: &str,
    extra: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    let (ink, soft) = match tone {
        NoticeTone::Info => (p.info, p.info_soft),
        NoticeTone::Warn => (p.warn, p.warn_soft),
        NoticeTone::Bad => (p.bad, p.bad_soft),
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, ink.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            if !body.is_empty() {
                ui.label(RichText::new(body).color(p.ink));
            }
            extra(ui);
        });
}
