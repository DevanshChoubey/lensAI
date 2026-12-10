//! The pieces the Upgrade check, Best practice and Helm hooks views share (Wave 39): the mock's
//! `.gline` (an icon and a sentence, tinted), the `.panel.gpan` (a titled box with a count chip),
//! and the muted note. Everything drawn comes from an answer of `kubecortex-api`; these only lay
//! it out (rule C5).

use crate::screens::pill::{PillTone, pill};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// How a line is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineTone {
    /// Plain.
    Info,
    /// Healthy.
    Ok,
    /// Needs a look.
    Warn,
    /// Blocks or fails.
    Bad,
}

/// One compact line with an icon (`.gline`): never a banner.
pub(crate) fn line(ui: &mut Ui, theme: &Theme, tone: LineTone, icon: &str, text: &str) {
    let p = theme.palette;
    let (ink, fill) = match tone {
        LineTone::Info => (p.ink_2, p.sheet_3),
        LineTone::Ok => (p.ok, p.ok_soft),
        LineTone::Warn => (p.warn, p.warn_soft),
        LineTone::Bad => (p.bad, p.bad_soft),
    };
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(icon).size(15.0).color(ink));
                ui.add(egui::Label::new(RichText::new(text).color(p.ink)).wrap());
            });
        });
}

/// A titled box with a count chip at the right of its title (`.panel.gpan`).
pub(crate) fn panel(
    ui: &mut Ui,
    theme: &Theme,
    (icon, title): (&str, &str),
    chip: Option<(PillTone, &str)>,
    body: impl FnOnce(&mut Ui),
) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(10)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(icon).size(16.0).color(p.ink_2));
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font(14.0))
                        .color(p.ink),
                );
                if let Some((tone, text)) = chip {
                    pill(ui, &p, tone, text);
                }
            });
            ui.add_space(8.0);
            body(ui);
        });
}

/// A muted note under a body.
pub(crate) fn note(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme.palette.ink_3)).wrap());
}
