//! A chart the source did not answer, on any Metrics tab: `Unsupported` with the reason, or the
//! error, and what it is not ("This is not zero").

use super::MetricsEvent;
use super::words::{chart_words, settings_link};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::{ContextId, MetricQuery, MetricsSourceView};

/// Why a chart has no model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unanswered {
    /// The source cannot answer it, and why.
    Unsupported(String),
    /// The query failed.
    Error(String),
}

/// Rounded frame for a card (`.ctr`).
pub(crate) fn card_frame(theme: &Theme) -> Frame {
    Frame::new()
        .fill(theme.palette.sheet)
        .stroke(Stroke::new(1.0, theme.palette.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(12, 10))
}

/// What an unanswered card needs.
pub(crate) struct CardInput<'a> {
    /// The theme.
    pub(crate) theme: &'a Theme,
    /// The zone times are shown in.
    pub(crate) zone: ClockZone,
    /// The context, for the settings link.
    pub(crate) context: &'a ContextId,
    /// The source, for "probed T".
    pub(crate) source: &'a MetricsSourceView,
}

/// A chart the source did not answer. `not_zero` is what it is not ("This is not zero
/// restarts. ...").
pub(crate) fn unanswered(
    ui: &mut Ui,
    input: &CardInput<'_>,
    query: MetricQuery,
    why: &Unanswered,
    not_zero: &str,
    events: &mut Vec<MetricsEvent>,
) {
    let theme = input.theme;
    let p = &theme.palette;
    let (title, unit_note) = chart_words(query);
    card_frame(theme).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.label(RichText::new(unit_note).size(12.0).color(p.ink_3));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (tone, word) = match why {
                    Unanswered::Unsupported(_) => (PillTone::Warn, "Unsupported"),
                    Unanswered::Error(_) => (PillTone::Bad, "Not read"),
                };
                pill(ui, p, tone, word);
            });
        });
        match why {
            Unanswered::Unsupported(reason) => {
                let probed = input.source.checked_at.map_or_else(
                    || "from Prometheus".to_owned(),
                    |at| format!("from Prometheus, probed {}", format_hms(at, input.zone)),
                );
                ui.label(RichText::new(probed).size(11.5).color(p.ink_3));
                let reason = if reason.ends_with('.') {
                    reason.clone()
                } else {
                    format!("{reason}.")
                };
                ui.label(RichText::new(reason).color(p.ink));
                ui.label(RichText::new(not_zero).color(p.ink_3));
                if settings_link(ui, theme, "What the source has") {
                    events.push(MetricsEvent::Settings(input.context.clone()));
                }
            }
            Unanswered::Error(message) => {
                ui.label(RichText::new(format!("The query failed: {message}.")).color(p.ink));
                ui.label(RichText::new("This is not zero.").color(p.ink_3));
                if settings_link(ui, theme, "Metrics source settings") {
                    events.push(MetricsEvent::Settings(input.context.clone()));
                }
            }
        }
    });
}

/// "Cached result" with Read again (`w17CachedNote`). True when Read again was pressed.
pub(crate) fn cached_notice(ui: &mut Ui, theme: &Theme, age: u64, step_seconds: u64) -> bool {
    let mut again = false;
    crate::screens::assistant::notice(
        ui,
        theme,
        crate::screens::assistant::NoticeTone::Info,
        "Cached result",
        &super::words::cached_words(age, step_seconds),
        |ui| {
            again = crate::screens::settings::widgets::button(
                ui,
                theme,
                "Read again",
                None,
                crate::screens::settings::widgets::Tone::Plain,
                None,
            )
            .clicked();
        },
    );
    ui.add_space(8.0);
    again
}
