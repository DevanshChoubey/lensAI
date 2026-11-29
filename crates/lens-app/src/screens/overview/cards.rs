//! The four stat cards (`.stat` in the mock): nodes ready, pods running, deployments available and
//! the control plane's version. Each is the engine's [`Count`] named in words; a count that was
//! not counted shows a word, never a number (rule A1).

use super::layout::sheet;
use super::words::{Figure, figure};
use crate::theme::{self, Palette, Theme};
use egui::{Align2, CornerRadius, FontId, RichText, Sense, Ui, vec2};
use egui_phosphor::regular as icon;
use lens_core::{Count, CountState, Overview};

/// How an icon box is tinted (`.sic.ok`, `.sic.warn`, `.sic.bad`, or the quiet default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Health {
    /// Everything is in the good state.
    Ok,
    /// Something is short of it, and the mock paints that amber.
    Warn,
    /// Something is short of it, and the mock paints that red.
    Bad,
    /// No verdict: the count is missing or partial.
    Neutral,
}

/// What one card shows.
struct Card<'a> {
    icon: &'a str,
    health: Health,
    figure: Figure,
    label: &'a str,
    detail: String,
}

/// The health of a count. The engine says when everything is in the good state (`unmet` is empty
/// for a complete count); a count that is missing or partial gives no verdict. `shortfall` is the
/// tone the mock gives that card when something is short.
fn health(count: &Count, shortfall: Health) -> Health {
    match count.state {
        CountState::Counted if count.unmet.is_empty() => Health::Ok,
        CountState::Counted => shortfall,
        CountState::Partial | CountState::Loading | CountState::Forbidden | CountState::Failed => {
            Health::Neutral
        }
    }
}

/// The small line: what is not in the good state, or why there is no number.
fn detail(count: &Count, all_good: &str, unmet_lead: &str) -> String {
    let figure = figure(count);
    match (count.state, figure.note) {
        (CountState::Counted, _) if count.unmet.is_empty() => all_good.to_owned(),
        (CountState::Counted, _) => format!("{unmet_lead}{}", count.unmet.join(", ")),
        (CountState::Partial, Some(note)) => {
            if count.unmet.is_empty() {
                note.to_owned()
            } else {
                format!("{unmet_lead}{}. {note}", count.unmet.join(", "))
            }
        }
        (
            CountState::Partial | CountState::Loading | CountState::Forbidden | CountState::Failed,
            note,
        ) => note.unwrap_or_default().to_owned(),
    }
}

/// Draws the four cards, or their loading state when the Overview has not been worked out.
pub(super) fn draw(
    ui: &mut Ui,
    theme: &Theme,
    overview: Option<&Overview>,
    index: usize,
    (width, min_height): (f32, f32),
) {
    let card = match (index, overview) {
        (0, Some(o)) => count_card(
            icon::HARD_DRIVES,
            "Nodes ready",
            &o.nodes_ready,
            Health::Bad,
            ("Every node is ready.", "Not ready: "),
        ),
        (1, Some(o)) => count_card(
            icon::CUBE,
            "Pods running",
            &o.pods_running,
            Health::Bad,
            ("Every pod is running and ready.", "Not running: "),
        ),
        (2, Some(o)) => count_card(
            icon::STACK,
            "Deployments available",
            &o.deployments_available,
            Health::Warn,
            ("Every deployment has its replicas.", "Short of replicas: "),
        ),
        (_, Some(o)) => control_plane(o.control_plane.as_deref()),
        (i, None) => loading(i),
    };
    stat(ui, theme, width, min_height, &card);
}

fn count_card<'a>(
    glyph: &'a str,
    label: &'a str,
    count: &Count,
    shortfall: Health,
    (all_good, unmet_lead): (&str, &str),
) -> Card<'a> {
    Card {
        icon: glyph,
        health: health(count, shortfall),
        figure: figure(count),
        label,
        detail: detail(count, all_good, unmet_lead),
    }
}

/// The control plane's version; a version that was not read is said so, not left blank.
fn control_plane(version: Option<&str>) -> Card<'_> {
    let (value, is_number, detail) = match version {
        Some(version) => (
            version.to_owned(),
            true,
            "The API server's version.".to_owned(),
        ),
        None => (
            "Unknown".to_owned(),
            false,
            "The API server's version has not been read.".to_owned(),
        ),
    };
    Card {
        icon: icon::CPU,
        health: Health::Neutral,
        figure: Figure {
            value,
            is_number,
            note: None,
        },
        label: "Control plane",
        detail,
    }
}

/// A card before the Overview has been worked out: a word, never a zero.
fn loading(index: usize) -> Card<'static> {
    let (glyph, label) = match index {
        0 => (icon::HARD_DRIVES, "Nodes ready"),
        1 => (icon::CUBE, "Pods running"),
        2 => (icon::STACK, "Deployments available"),
        _ => (icon::CPU, "Control plane"),
    };
    Card {
        icon: glyph,
        health: Health::Neutral,
        figure: Figure {
            value: "Loading".to_owned(),
            is_number: false,
            note: None,
        },
        label,
        detail: "Waiting for the first answer from the API server.".to_owned(),
    }
}

fn tint(p: &Palette, health: Health) -> (egui::Color32, egui::Color32) {
    match health {
        Health::Ok => (p.ok, p.ok_soft),
        Health::Warn => (p.warn, p.warn_soft),
        Health::Bad => (p.bad, p.bad_soft),
        Health::Neutral => (p.ink_2, p.sheet_2),
    }
}

fn stat(ui: &mut Ui, theme: &Theme, width: f32, min_height: f32, card: &Card<'_>) {
    let p = &theme.palette;
    sheet(ui, theme, width, min_height, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let (ink, soft) = tint(p, card.health);
        let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(9), soft);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            card.icon,
            FontId::proportional(16.0),
            ink,
        );
        ui.add_space(6.0);
        let value = RichText::new(&card.figure.value).font(theme::semibold_font(24.0));
        ui.label(if card.figure.is_number {
            value.color(p.ink)
        } else {
            value.color(p.ink_3)
        });
        ui.label(
            RichText::new(card.label)
                .font(theme::semibold_font(13.0))
                .color(p.ink_2),
        );
        ui.label(RichText::new(&card.detail).size(12.0).color(p.ink_3));
    });
}
