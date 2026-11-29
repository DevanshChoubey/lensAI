//! Drawing the palette (`.palette` in `design/mock/index.html`): the input row, the list and the
//! footer of keys, in a modal 640 px wide, 12% down from the top of the window.

use super::{Choice, OpenState, Source};
use crate::keymap::view::{SCRIM, chip_and_label};
use crate::keymap::{HintOn, hints};
use crate::theme::{self, Theme, icons};
use egui::{
    Align2, Context, CornerRadius, FontId, Frame, Id, Margin, Modal, RichText, ScrollArea, Sense,
    Stroke, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};

/// The input's hint text, as in the mock.
pub const PLACEHOLDER: &str = "Go to a screen, pod, deployment or context";

/// Width (`.palette{width:640px}`).
const WIDTH: f32 = 640.0;
/// What the dialog keeps clear on each side of a narrow window.
const GUTTER: f32 = 32.0;
/// Distance from the top, as a fraction of the window height (`padding-top:12vh`).
const TOP_FRACTION: f32 = 0.12;
/// The list's tallest, as a fraction of the window height (`max-height:50vh`).
const LIST_FRACTION: f32 = 0.5;
/// One entry: 8 px padding twice around a 20 px line.
const ROW_HEIGHT: f32 = 36.0;
/// The input's id, so tests and the focus logic can name it.
const INPUT: &str = "palette-input";

/// What happened in a frame.
pub(super) struct Outcome {
    pub picked: Option<Choice>,
    pub close: bool,
}

/// Draws the modal for `state` and says what was picked or whether it should close.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn draw(
    ctx: &Context,
    theme: &Theme,
    state: &mut OpenState,
    source: &Source<'_>,
) -> Outcome {
    let p = theme.palette;
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - GUTTER).max(0.0);
    let id = Id::new("palette");
    let area = Modal::default_area(id).anchor(
        Align2::CENTER_TOP,
        vec2(0.0, screen.height() * TOP_FRACTION),
    );
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let max_list = screen.height() * LIST_FRACTION;
    let mut picked = None;
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(SCRIM)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            input_row(ui, theme, state);
            state.refresh(source);
            // `.palette ul{padding:6px}`.
            ui.add_space(6.0);
            picked = list(ui, theme, state, max_list);
            ui.add_space(6.0);
            footer(ui, theme);
        });
    Outcome {
        picked,
        close: response.should_close(),
    }
}

/// `.pin`: the magnifier and the input, with a rule under it.
fn input_row(ui: &mut Ui, theme: &Theme, state: &mut OpenState) {
    let p = theme.palette;
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new(icons::MAGNIFYING_GLASS)
                        .size(18.0)
                        .color(p.ink_3),
                );
                let input = ui.add(
                    TextEdit::singleline(&mut state.query)
                        .id(Id::new(INPUT))
                        .hint_text(PLACEHOLDER)
                        .font(FontId::proportional(15.0))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(f32::INFINITY),
                );
                // Typing is what the palette is for: the input keeps the keyboard.
                if state.focus || !input.has_focus() {
                    input.request_focus();
                    state.focus = false;
                }
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
}

/// The words for no match.
fn nothing_matches(ui: &mut Ui, p: &crate::theme::Palette) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.label(RichText::new("Nothing matches. Try a pod name or a screen.").color(p.ink_3));
        });
}

/// `ul`: the matches, or the words for none. Returns what a click picked.
#[expect(
    clippy::float_arithmetic,
    reason = "scroll offsets in points (rule A8)"
)]
fn list(ui: &mut Ui, theme: &Theme, state: &mut OpenState, max_height: f32) -> Option<Choice> {
    let p = theme.palette;
    if state.shown.is_empty() {
        nothing_matches(ui, &p);
        return None;
    }
    let mut picked = None;
    let rows = state.shown.len();
    let mut area = ScrollArea::vertical()
        .id_salt("palette-list")
        .max_height(max_height)
        .auto_shrink([false, true]);
    if state.follow {
        let top = ROW_HEIGHT * f32::from(u16::try_from(state.selected).unwrap_or(u16::MAX));
        let view = state.viewport.max(ROW_HEIGHT);
        if top < state.scroll {
            area = area.vertical_scroll_offset(top);
        } else if top + ROW_HEIGHT > state.scroll + view {
            area = area.vertical_scroll_offset(top + ROW_HEIGHT - view);
        }
        state.follow = false;
    }
    let selected = state.selected;
    let output = area.show_rows(ui, ROW_HEIGHT, rows, |ui, range| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for index in range {
            let Some(entry) = state.shown.get(index).and_then(|i| state.entries.get(*i)) else {
                continue;
            };
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
            let enabled = entry.unavailable.is_none();
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::Button, enabled, index == selected, &entry.label)
            });
            let inner = rect.shrink2(vec2(6.0, 0.0));
            if index == selected || (response.hovered() && enabled) {
                let fill = if index == selected {
                    p.sheet_2
                } else {
                    p.sheet_3
                };
                ui.painter()
                    .rect_filled(inner, CornerRadius::same(theme.radii.m), fill);
            }
            let dim = if enabled { 1.0 } else { 0.5 };
            let icon = if index == selected { p.accent } else { p.ink_3 };
            let painter = ui.painter();
            painter.text(
                inner.left_center() + vec2(10.0, 0.0),
                Align2::LEFT_CENTER,
                entry.icon,
                FontId::proportional(16.0),
                icon.gamma_multiply(dim),
            );
            painter.text(
                inner.left_center() + vec2(36.0, 0.0),
                Align2::LEFT_CENTER,
                &entry.label,
                FontId::proportional(13.0),
                p.ink.gamma_multiply(dim),
            );
            painter.text(
                inner.right_center() - vec2(10.0, 0.0),
                Align2::RIGHT_CENTER,
                entry.unavailable.unwrap_or(entry.kind.as_str()),
                FontId::proportional(12.0),
                p.ink_3,
            );
            if response.clicked() && enabled {
                picked = Some(entry.choice.clone());
            }
        }
    });
    state.scroll = output.state.offset.y;
    state.viewport = output.inner_rect.height();
    picked
}

/// `.hint`: the keys, from the table, and the `>` tip.
fn footer(ui: &mut Ui, theme: &Theme) {
    let p = theme.palette;
    let radius = theme.radii.xl;
    let rect = Frame::new()
        .fill(p.sheet_2)
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 0,
            sw: radius,
            se: radius,
        })
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for binding in hints(HintOn::Palette) {
                    chip_and_label(ui, &p, binding.display, binding.short);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let tip = |text: &str| RichText::new(text).size(12.0).color(p.ink_3);
                    ui.label(tip("Type"));
                    ui.label(tip(">").font(theme::semibold_font(12.0)));
                    ui.label(tip("for commands"));
                });
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
}
