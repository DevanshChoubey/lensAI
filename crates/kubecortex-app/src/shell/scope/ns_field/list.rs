//! The namespace list under the field: what the text does, and the namespaces to tick (Wave 23).

use super::{Counts, Info, count_for, matching};
use crate::shell::parts::{Odd, odd_now};
use crate::shell::scope::NamespaceChoices;
use crate::theme::Palette;
use crate::tick::{self, Look, SIDE};
use egui::{
    Align, Align2, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    TextStyle, Ui, Vec2, WidgetInfo, WidgetType, vec2,
};
use kubecortex_core::NamespaceScope;

/// The list's width (`.nsf-menu{width:340px}`).
const LIST_WIDTH: f32 = 340.0;
/// The most the namespaces take before they scroll (`.rows23{max-height:340px}`).
const ROWS_HEIGHT: f32 = 340.0;

/// What a row leaves free after its pod count.
const ROW_END: f32 = 8.0;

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
         rows; it does not change what KubeCortex AI watches.",
        info.shown, info.total, info.noun
    )
}

/// What was chosen in the list.
pub(super) struct Choice {
    pub(super) scope: NamespaceScope,
    /// The list stays open for the next tick.
    pub(super) stay: bool,
}

/// What the text under the list says (Z7 once the scope is full).
fn footer(scope: &NamespaceScope, enter: bool) -> String {
    let max = NamespaceScope::MAX;
    match (scope.is_full(), enter) {
        (true, _) => format!("{max} at most. For more, use All namespaces"),
        (false, true) => {
            "Enter scopes to the first match \u{b7} Ticking changes what KubeCortex AI watches"
                .to_owned()
        }
        (false, false) => "Ticking changes what KubeCortex AI watches".to_owned(),
    }
}

/// Draws the list; returns the scope a tick or the footer asked for.
#[expect(
    clippy::too_many_lines,
    reason = "one list: the text line, the namespaces and the footer, in the order they are drawn"
)]
pub(super) fn list(ui: &mut Ui, input: &ListIn<'_>) -> Option<Choice> {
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
            let mut names: Vec<String> = match input.choices {
                Some(NamespaceChoices::Names { names, .. }) => names.clone(),
                Some(NamespaceChoices::Loading | NamespaceChoices::Unavailable(_)) | None => {
                    Vec::new()
                }
            };
            if !names.is_empty() {
                // One in scope that the cluster no longer lists can still be unticked.
                let gone = input.scope.names().iter().filter(|n| !names.contains(n));
                let gone: Vec<String> = gone.cloned().collect();
                names.extend(gone);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Namespaces").size(12.0).color(p.ink_3));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // It ends where the rows' pod counts end.
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(ROW_END);
                    if !names.is_empty() {
                        let words = match input.scope {
                            NamespaceScope::All => format!("all {} in scope", names.len()),
                            NamespaceScope::One(_) | NamespaceScope::Several(_) => {
                                format!("{} of {} in scope", input.scope.names().len(), names.len())
                            }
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
                    let shown = matching(&names, needle);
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
                        .max_height(ROWS_HEIGHT)
                        .show(ui, |ui| {
                            for (index, name) in shown.iter().enumerate() {
                                let ticked = input.scope.names().contains(name);
                                let row = Row {
                                    name,
                                    ticked,
                                    off: !ticked && input.scope.is_full(),
                                    highlight: !needle.is_empty() && index == 0,
                                    count: input.counts.as_ref().and_then(|c| count_for(c, name)),
                                };
                                if row.show(ui, p) {
                                    picked = Some(Choice {
                                        scope: super::tick(input.scope, name),
                                        stay: true,
                                    });
                                }
                            }
                        });
                }
            }
            ui.separator();
            let enter = !input.query.is_empty()
                && input.offers_from_text
                && !input.info.is_some_and(|i| i.to_rows);
            if bottom(
                ui,
                p,
                &footer(input.scope, enter),
                input.scope.is_narrowed(),
            ) {
                picked = Some(Choice {
                    scope: NamespaceScope::All,
                    stay: false,
                });
            }
        });
    picked
}

/// The footer: what ticking does, and "All namespaces" on the same centre line, however many lines
/// the words take. Returns whether the button was clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn bottom(ui: &mut Ui, p: &Palette, note: &str, enabled: bool) -> bool {
    const ALL: &str = "All namespaces";
    let wide = |ui: &Ui, words: RichText, style: TextStyle, width: f32| {
        egui::WidgetText::from(words)
            .into_galley(ui, Some(egui::TextWrapMode::Wrap), width, style)
            .size()
    };
    let gap = ui.spacing().item_spacing.x;
    let button = wide(ui, RichText::new(ALL), TextStyle::Button, f32::INFINITY).x
        + 2.0 * ui.spacing().button_padding.x;
    let words = RichText::new(note).size(11.5).color(p.ink_3);
    let left = (ui.available_width() - button - gap).max(0.0);
    let lines = wide(ui, words.clone(), TextStyle::Body, left).y;
    let size = vec2(
        ui.available_width(),
        lines.max(ui.spacing().interact_size.y),
    );
    let rtl = Layout::right_to_left(Align::Center);
    ui.allocate_ui_with_layout(size, rtl, |ui| {
        ui.set_min_height(size.y);
        let all = ui.add_enabled(enabled, egui::Button::new(ALL));
        let rest = vec2(ui.available_width(), size.y);
        ui.allocate_ui_with_layout(rest, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(size.y);
            ui.add(egui::Label::new(words).wrap());
        });
        all.clicked()
    })
    .inner
}

/// One namespace to tick.
struct Row<'a> {
    name: &'a str,
    ticked: bool,
    /// The scope is full and this one is not in it.
    off: bool,
    highlight: bool,
    /// Its pods, when the rows say how many.
    count: Option<usize>,
}

impl Row<'_> {
    /// Draws the box, the name, then why the namespace differs and its pod count. Returns whether
    /// it was clicked.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn show(&self, ui: &mut Ui, p: &Palette) -> bool {
        let sense = if self.off {
            Sense::hover()
        } else {
            Sense::click()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), sense);
        if !self.off && (self.highlight || response.hovered()) {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.sheet_2);
        }
        let square =
            Rect::from_center_size(rect.left_center() + vec2(16.0, 0.0), Vec2::splat(SIDE));
        let look = Look {
            enabled: !self.off,
            hovered: response.hovered(),
            focused: response.has_focus(),
        };
        tick::paint(ui.painter(), p, square, self.ticked.into(), look);
        // What is at the right first: it is never covered, so the name has what it leaves.
        let odd = odd_now(ui.ctx(), self.name);
        let mut end = rect.right() - ROW_END;
        let count = self
            .count
            .filter(|_| odd.as_ref().is_none_or(Odd::has_count));
        let count = count.map(|n| {
            if n == 1 {
                "1 pod".to_owned()
            } else {
                format!("{n} pods")
            }
        });
        for (words, ink) in [(count, p.ink_3), (odd.map(|o| o.words()), p.warn)] {
            if let Some(words) = words {
                let at = egui::pos2(end, rect.center().y);
                let font = FontId::proportional(12.0);
                end = ui
                    .painter()
                    .text(at, Align2::RIGHT_CENTER, words, font, ink)
                    .left()
                    - 8.0;
            }
        }
        let start = rect.left() + 33.0;
        let ink = if self.off { p.ink_3 } else { p.ink };
        let words = egui::WidgetText::from(RichText::new(self.name).size(13.0).color(ink));
        let galley = words.into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (end - start).max(0.0),
            FontId::proportional(13.0),
        );
        let cut = galley.elided;
        let top = rect.center().y - galley.size().y / 2.0;
        ui.painter().galley(egui::pos2(start, top), galley, ink);
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, !self.off, self.ticked, self.name)
        });
        let clicked = response.clicked();
        if self.off {
            response.on_hover_text(format!("{} at most", NamespaceScope::MAX));
        } else if cut {
            response.on_hover_text(self.name);
        }
        clicked
    }
}
