//! The list filter (Wave 14, the mock's `lfField`): one field per list screen, in the header row.
//! `/` puts the cursor in it; Esc clears it, and a second Esc leaves it, so a third reaches the
//! list (the side pane). While it has text it is tinted and shows "N of M" and a clear button.
//!
//! The text is the shell's, kept per context and screen ([`super::Shell`]), so a filter typed on
//! one tab never shows on another or after a context switch. Matching is the screen's; this only
//! draws (rule C5: the counts are the rows the screen holds).

use crate::theme::Theme;
use egui::{
    Align, EventFilter, Frame, Id, Key, Layout, Margin, Modifiers, Rect, RichText, Stroke,
    TextEdit, Ui, UiBuilder, WidgetInfo, WidgetType,
};
use egui_phosphor::regular::{FUNNEL_SIMPLE, X};

/// What the field says about the list it filters.
#[derive(Debug, Clone, Copy)]
pub struct FilterSpec<'a> {
    /// The rows, plural: "pods". The field is named "Filter pods".
    pub noun: &'a str,
    /// Rows the filter lets through.
    pub shown: usize,
    /// Rows in the list.
    pub total: usize,
    /// Whether the namespace is matched too (the list spans namespaces).
    pub by_namespace: bool,
}

/// Below this much room in the header row the field goes under it, at the top of the list.
const MIN_ROOM: f32 = 220.0;

/// Where a `/` press waits for the field.
const FOCUS: &str = "list-filter-focus";

/// Asks the list filter drawn this frame for the keyboard (the `/` key).
pub fn request_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(FOCUS), true));
}

/// Drops a `/` press no field took (a screen without one), so it does not focus a later one.
pub fn forget_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)));
}

fn take_focus(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)))
        .unwrap_or(false)
}

/// Draws the field into `free` (the header row's room left of the state) or, without enough
/// room, into `ui` itself. Returns the right edge it took in the row, if it drew there.
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    free: Option<Rect>,
    (id, text): (Id, &mut String),
    spec: &FilterSpec<'_>,
) -> Option<f32> {
    if let Some(free) = free.filter(|r| r.width() >= MIN_ROOM) {
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(free)
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(free);
        field(&mut row, theme, (id, text), spec);
        Some(row.min_rect().right())
    } else {
        field(ui, theme, (id, text), spec);
        ui.add_space(8.0);
        None
    }
}

fn field(ui: &mut Ui, theme: &Theme, (id, text): (Id, &mut String), spec: &FilterSpec<'_>) {
    let p = &theme.palette;
    let on = !text.trim().is_empty();
    let (fill, line) = if on {
        (p.accent_soft, p.accent_line)
    } else {
        (p.sheet, p.line_2)
    };
    let hint = if spec.by_namespace {
        "Filter by name or namespace"
    } else {
        "Filter by name"
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(egui::CornerRadius::same(theme.radii.m))
        .inner_margin(Margin {
            left: 9,
            right: 5,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(FUNNEL_SIMPLE).color(p.ink_3));
                let width = if on { 170.0 } else { 210.0 };
                if crate::keymap::modal_open(ui.ctx()) {
                    // Under a modal (the palette, a confirmation) the screen behind is inert, as
                    // its keys are: the field is drawn, not offered.
                    inert(ui, theme, text, (hint, width));
                    return;
                }
                let response = TextEdit::singleline(text)
                    .id(id)
                    .hint_text(hint)
                    .frame(Frame::NONE)
                    .desired_width(width)
                    // Esc is the field's while it has the keyboard: it clears, then leaves.
                    .event_filter(EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                        ..EventFilter::default()
                    })
                    .show(ui)
                    .response;
                let name = format!("Filter {}", spec.noun);
                ui.ctx()
                    .accesskit_node_builder(response.id, |node| node.set_label(name));
                if take_focus(ui.ctx()) {
                    response.request_focus();
                }
                if response.has_focus()
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                {
                    if text.is_empty() {
                        response.surrender_focus();
                    } else {
                        text.clear();
                        ui.ctx().request_repaint();
                    }
                }
                if response.changed() {
                    // The screen counted with the text it had; draw again with the new one.
                    ui.ctx().request_repaint();
                }
                if on {
                    ui.label(
                        RichText::new(format!("{} of {}", spec.shown, spec.total))
                            .size(11.0)
                            .color(p.ink_3),
                    );
                    if clear_button(ui, theme) {
                        text.clear();
                        ui.ctx().request_repaint();
                    }
                } else {
                    ui.label(RichText::new("/").size(11.0).color(p.ink_3))
                        .on_hover_text("Filter this list (/). Esc clears, then leaves the field.");
                }
            });
        });
}

/// The field's look without the field: its text, or the hint, painted.
fn inert(ui: &mut Ui, theme: &Theme, text: &str, (hint, width): (&str, f32)) {
    let p = &theme.palette;
    let (words, colour) = if text.is_empty() {
        (hint, p.ink_3)
    } else {
        (text, p.ink)
    };
    let galley =
        ui.painter()
            .layout_no_wrap(words.to_owned(), egui::FontId::proportional(13.0), colour);
    let height = ui.spacing().interact_size.y;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let at = egui::Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect);
    ui.painter()
        .with_clip_rect(rect)
        .galley(at.min, galley, colour);
}

fn clear_button(ui: &mut Ui, theme: &Theme) -> bool {
    let button = egui::Button::new(RichText::new(X).color(theme.palette.ink_3)).frame(false);
    let response = ui.add(button).on_hover_text("Clear filter (Esc)");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear filter"));
    response.clicked()
}
