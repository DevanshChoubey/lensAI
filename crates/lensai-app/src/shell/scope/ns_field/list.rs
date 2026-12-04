//! The namespace list under the field: what the text does, and one namespace to choose.

use super::{Counts, Info, count_for, matching, tick};
use crate::shell::scope::NamespaceChoices;
use crate::theme::Palette;
use egui::{
    Align2, CornerRadius, FontId, Frame, Margin, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, vec2,
};
use lensai_core::NamespaceScope;

/// The list's width (`.nsf-menu{width:340px}`).
const LIST_WIDTH: f32 = 340.0;

/// What the list shows.
pub(super) struct ListIn<'a> {
    pub(super) palette: &'a Palette,
    pub(super) radius: u8,
    pub(super) scope: &'a NamespaceScope,
    pub(super) choices: Option<&'a NamespaceChoices>,
    pub(super) query: &'a str,
    pub(super) info: Option<&'a Info<'a>>,
    pub(super) offers_from_text: bool,
    pub(super) counts: Option<Counts>,
}

/// The line that says what the text does (N2).
pub(in crate::shell) fn text_line(info: &Info<'_>, query: &str) -> String {
    let what = if info.by_namespace {
        "name or namespace"
    } else {
        "name"
    };
    format!(
        "Rows whose {what} contains \u{201c}{query}\u{201d} are shown: {} of {} {}. This hides \
         rows; it does not change what lensAI watches.",
        info.shown, info.total, info.noun
    )
}

/// Draws the list; returns the scope a tick or the footer asked for.
#[expect(
    clippy::too_many_lines,
    reason = "one list: the text line, the namespaces and the footer, in the order they are drawn"
)]
pub(super) fn list(ui: &mut Ui, input: &ListIn<'_>) -> Option<NamespaceScope> {
    let p = input.palette;
    let mut picked = None;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(input.radius))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(LIST_WIDTH);
            ui.spacing_mut().item_spacing.y = 2.0;
            if let (Some(info), false) = (input.info, input.query.is_empty()) {
                ui.add(
                    egui::Label::new(
                        RichText::new(text_line(info, input.query))
                            .size(12.0)
                            .color(p.ink_2),
                    )
                    .wrap(),
                );
                ui.separator();
            }
            let names: &[String] = match input.choices {
                Some(NamespaceChoices::Names { names, .. }) => names,
                Some(NamespaceChoices::Loading | NamespaceChoices::Unavailable(_)) | None => &[],
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Namespace scope").size(12.0).color(p.ink_3));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !names.is_empty() {
                        let words = match input.scope {
                            NamespaceScope::All => format!("all {} in scope", names.len()),
                            NamespaceScope::One(_) => format!("1 of {} in scope", names.len()),
                        };
                        ui.label(RichText::new(words).size(11.5).color(p.ink_3));
                    }
                });
            });
            match input.choices {
                Some(NamespaceChoices::Loading) | None => {
                    ui.label(RichText::new("Loading namespaces...").color(p.ink_3));
                }
                Some(NamespaceChoices::Unavailable(why)) => {
                    ui.label(RichText::new(why).color(p.warn));
                }
                Some(NamespaceChoices::Names { caveat, .. }) => {
                    if let Some(caveat) = caveat {
                        ui.label(RichText::new(caveat).size(12.0).color(p.warn));
                    }
                    // Typing on a list screen narrows the rows; the list below it narrows too.
                    let needle = if input.offers_from_text {
                        input.query
                    } else {
                        ""
                    };
                    let shown = matching(names, needle);
                    if shown.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "No namespace matches \u{201c}{needle}\u{201d}."
                            ))
                            .size(12.5)
                            .color(p.ink_3),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for (index, name) in shown.iter().enumerate() {
                                let ticked =
                                    matches!(input.scope, NamespaceScope::One(n) if n == *name);
                                let count = input.counts.as_ref().and_then(|c| count_for(c, name));
                                let highlight = !needle.is_empty() && index == 0;
                                if row(ui, p, name, ticked, highlight, count) {
                                    picked = Some(tick(input.scope, name));
                                }
                            }
                        });
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let note = match (input.query.is_empty(), input.offers_from_text) {
                    (false, true) => "Enter scopes to the first match \u{b7} One at a time",
                    _ => "One at a time \u{b7} Changes what lensAI watches",
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let enabled = matches!(input.scope, NamespaceScope::One(_));
                    let all = ui.add_enabled(enabled, egui::Button::new("All namespaces"));
                    if all.clicked() {
                        picked = Some(NamespaceScope::All);
                    }
                    // What the button leaves is the note's; it wraps there.
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(note).size(11.5).color(p.ink_3)).wrap(),
                        );
                    });
                });
            });
        });
    picked
}

/// One namespace row: the single-choice mark, the name and its pod count.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn row(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    ticked: bool,
    highlight: bool,
    count: Option<usize>,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if highlight || response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), p.sheet_2);
    }
    // A single-choice mark (a radio), not a checkbox: the engine's scope is one namespace or all
    // of them, so picking another replaces the current one. Several namespaces at once (the
    // mock's checkboxes) are a pending owner decision; the engine takes one.
    let centre = rect.left_center() + vec2(16.0, 0.0);
    ui.painter().circle(
        centre,
        8.0,
        p.sheet,
        Stroke::new(1.5, if ticked { p.accent } else { p.line_2 }),
    );
    if ticked {
        ui.painter().circle_filled(centre, 4.0, p.accent);
    }
    // The count first: it is never covered, so the name has what it leaves.
    let mut end = rect.right() - 8.0;
    if let Some(n) = count {
        let words = if n == 1 {
            "1 pod".to_owned()
        } else {
            format!("{n} pods")
        };
        let drawn = ui.painter().text(
            rect.right_center() - vec2(8.0, 0.0),
            Align2::RIGHT_CENTER,
            words,
            FontId::proportional(12.0),
            p.ink_3,
        );
        end = drawn.left() - 8.0;
    }
    let start = rect.left() + 33.0;
    let words = egui::WidgetText::from(RichText::new(name).size(13.0).color(p.ink));
    let galley = words.into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (end - start).max(0.0),
        FontId::proportional(13.0),
    );
    let cut = galley.elided;
    let top = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(egui::pos2(start, top), galley, p.ink);
    let response = if cut {
        response.on_hover_text(name)
    } else {
        response
    };
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, ticked, name));
    response.clicked()
}
