//! The small controls of the logs view: segments, buttons, chips and the filter box, drawn as the
//! mock's `.seg`, `.btn`, `.chip` and `.search`.

use crate::theme::{self, Palette, Theme};
use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Response, RichText, Sense, Stroke, StrokeKind,
    TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};

/// A segmented control (`.seg`). Returns the index of the item clicked, if any. `pressed` marks
/// the items drawn raised.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn segment(ui: &mut Ui, theme: &Theme, items: &[(&str, bool)]) -> Option<usize> {
    let p = &theme.palette;
    let mut clicked = None;
    Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (index, (label, pressed)) in items.iter().enumerate() {
                    let ink = if *pressed { p.ink } else { p.ink_2 };
                    let galley = ui.painter().layout_no_wrap(
                        (*label).to_owned(),
                        FontId::proportional(13.0),
                        ink,
                    );
                    let size = vec2(galley.size().x + 20.0, 22.0);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Button, true, *pressed, *label)
                    });
                    if *pressed {
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(5),
                            p.sheet,
                            Stroke::new(1.0, p.line),
                            StrokeKind::Inside,
                        );
                    }
                    let ink = if response.hovered() { p.ink } else { ink };
                    ui.painter().galley(
                        egui::pos2(
                            rect.center().x - galley.size().x / 2.0,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        ink,
                    );
                    if response.clicked() {
                        clicked = Some(index);
                    }
                    response.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            });
        });
    clicked
}

/// A button (`.btn`): 28 px high, with the accent colours while `pressed`. A disabled one is
/// dimmed and only answers hover (for its tooltip).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn button(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    pressed: bool,
    enabled: bool,
) -> Response {
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let ink = fade(if pressed { p.accent } else { p.ink });
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), ink);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 28.0), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, pressed, label));
    let fill = if pressed {
        p.accent_soft
    } else if enabled && response.hovered() {
        p.sheet_2
    } else {
        p.sheet
    };
    let border = if pressed { p.accent_line } else { p.line_2 };
    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        fade(fill),
        Stroke::new(1.0, fade(border)),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        ink,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A chip (`.chip`, `.chip.on`): a rounded label that is on or off.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn chip(ui: &mut Ui, p: &Palette, label: &str, on: bool) -> Response {
    let ink = if on { p.accent } else { p.ink_2 };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(12.0), ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 20.0, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, label));
    let (fill, border) = if on {
        (p.accent_soft, p.accent_line)
    } else if response.hovered() {
        (p.sheet, p.line_2)
    } else {
        (p.sheet, p.line)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A chip with a coloured dot (U4): the chip itself is neutral (a selected one has the sheet's
/// neutral fill and a darker border, never the accent), and the dot carries the identity.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn dot_chip(ui: &mut Ui, p: &Palette, label: &str, on: bool, dot: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(12.0), p.ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 20.0 + 14.0, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, label));
    let (fill, border) = if on {
        (p.sheet_3, p.line_2)
    } else if response.hovered() {
        (p.sheet_2, p.line_2)
    } else {
        (p.sheet, p.line)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter()
        .circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 3.0, dot);
    ui.painter().galley(
        egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The filter box (`.search`, 320 px wide as in the logs toolbar): a magnifier and a text field.
/// True when the text changed.
pub(super) fn search(ui: &mut Ui, theme: &Theme, text: &mut String, hint: &str) -> bool {
    let p = &theme.palette;
    let mut changed = false;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin {
            left: 10,
            right: 6,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(theme::icons::MAGNIFYING_GLASS).color(p.ink_3));
                let edit = ui.add(
                    TextEdit::singleline(text)
                        .hint_text(hint)
                        .frame(egui::Frame::NONE)
                        .desired_width(290.0),
                );
                changed = edit.changed();
            });
        });
    changed
}
