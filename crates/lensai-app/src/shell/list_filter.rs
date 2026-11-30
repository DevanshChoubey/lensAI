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
    /// The placeholder, naming what is matched, for a list that matches more than the name and
    /// the namespace ("Filter by name, kind or namespace"). `None` is the Wave 14 wording, from
    /// `by_namespace`.
    pub hint: Option<&'a str>,
    /// Whether `↓` and `Enter` in the field move to the rows: the field lets go of the keyboard
    /// and [`super::ContentCtx::filter_field`] returns true, for the screen to step its selection
    /// to the first row shown (the mock's `moveSel(1)`).
    pub to_rows: bool,
}

/// Whether `filter` is empty or one of `fields` contains it, ignoring case (the mock's `lfAny`).
/// The screen passes only what its row shows, so nothing else (a Secret's keys or values) can
/// ever match.
pub fn matches_any<'a>(filter: &str, fields: impl IntoIterator<Item = &'a str>) -> bool {
    let needle = filter.trim().to_lowercase();
    needle.is_empty()
        || fields
            .into_iter()
            .any(|field| field.to_lowercase().contains(&needle))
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
/// room, into `ui` itself. Returns the right edge it took in the row, if it drew there, and
/// whether `↓` or `Enter` moved from the field to the rows (only with [`FilterSpec::to_rows`]).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    free: Option<Rect>,
    (id, text): (Id, &mut String),
    spec: &FilterSpec<'_>,
) -> (Option<f32>, bool) {
    if let Some(free) = free.filter(|r| r.width() >= MIN_ROOM) {
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(free)
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(free);
        let down = field(&mut row, theme, (id, text), spec);
        (Some(row.min_rect().right()), down)
    } else {
        let down = field(ui, theme, (id, text), spec);
        ui.add_space(8.0);
        (None, down)
    }
}

/// `↓` or `Enter` pressed while the field has the keyboard: the field lets go of it, and the
/// press is the field's (a list key would otherwise see it too).
fn leave_to_rows(ui: &Ui, id: Id) -> bool {
    if !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    let pressed = ui.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::NONE, Key::Enter)
    });
    if pressed {
        ui.memory_mut(|m| m.surrender_focus(id));
        ui.ctx().request_repaint();
    }
    pressed
}

/// The placeholder: the screen's own, or the Wave 14 wording.
fn hint<'a>(spec: &FilterSpec<'a>) -> &'a str {
    spec.hint.unwrap_or(if spec.by_namespace {
        "Filter by name or namespace"
    } else {
        "Filter by name"
    })
}

/// Esc in the field: clears its text, or, when it is empty, leaves the field.
fn escape(ui: &mut Ui, response: &egui::Response, text: &mut String) {
    if response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if text.is_empty() {
            response.surrender_focus();
        } else {
            text.clear();
            ui.ctx().request_repaint();
        }
    }
}

fn field(ui: &mut Ui, theme: &Theme, (id, text): (Id, &mut String), spec: &FilterSpec<'_>) -> bool {
    let p = &theme.palette;
    let on = !text.trim().is_empty();
    let (fill, line) = if on {
        (p.accent_soft, p.accent_line)
    } else {
        (p.sheet, p.line_2)
    };
    let hint = hint(spec);
    let mut down = false;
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
                down = spec.to_rows && leave_to_rows(ui, id);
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
                escape(ui, &response, text);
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
    down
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
