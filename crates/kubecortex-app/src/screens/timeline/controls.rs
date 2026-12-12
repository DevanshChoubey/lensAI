//! The two controls the Timeline and Compare share: the segmented switch (`.seg`) and the
//! labelled drop-down (`w40Sel`). Both only draw; the caller owns the value.

use crate::theme::Theme;
use egui::{
    Button, CornerRadius, Frame, Margin, RichText, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};

/// A segmented switch named `label` (for the accessibility tree). True when the value changed.
pub(crate) fn seg<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let p = &theme.palette;
    let mut changed = false;
    let framed = Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (value, text) in options {
                    let on = *current == *value;
                    let button =
                        Button::new(RichText::new(*text).color(if on { p.ink } else { p.ink_2 }))
                            .fill(if on {
                                p.sheet
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(5))
                            .min_size(vec2(0.0, 24.0))
                            .selected(on);
                    if ui.add(button).clicked() && !on {
                        *current = *value;
                        changed = true;
                    }
                }
            });
        });
    framed
        .response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, label));
    changed
}

/// A drop-down with its label at the left. `options` are (value, shown); `current` is the value
/// now. Returns the value picked this frame.
pub(crate) fn picker(
    ui: &mut Ui,
    theme: &Theme,
    (id, label): (&str, &str),
    current: &str,
    (options, width): (&[(String, String)], f32),
) -> Option<String> {
    ui.label(RichText::new(label).color(theme.palette.ink_2));
    bare_picker(ui, (id, label), current, options, width)
}

/// The width `text` takes as a button's or a label's words, with no wrap.
pub(crate) fn text_width(ui: &Ui, text: &str) -> f32 {
    egui::WidgetText::from(text)
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
        .size()
        .x
}

/// The width [`seg`] takes for `options`: its 2-point frame, each button's words and padding, and
/// the 2 points between buttons.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn seg_width(ui: &Ui, options: &[&str]) -> f32 {
    let pad = ui.spacing().button_padding.x * 2.0;
    // Each button after the first adds its words, its padding and the 2-point gap before it.
    let words: f32 = options.iter().map(|o| text_width(ui, o) + pad + 2.0).sum();
    words + 2.0
}

/// Splits parts of `widths` into rows no wider than `room`, `gap` apart, in order: the mock's
/// header wraps its controls (`flex-wrap:wrap`) and egui's own wrap cannot move a drop-down or a
/// segmented switch, which draw in a row of their own.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn flow(widths: &[f32], room: f32, gap: f32) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0;
    for (i, w) in widths.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if used + gap + w <= room => {
                row.push(i);
                used += gap + w;
            }
            _ => {
                rows.push(vec![i]);
                used = *w;
            }
        }
    }
    rows
}

/// A drop-down `width` points wide with no label drawn: `label` is its accessible name only, as
/// the mock's selects carry an `aria-label` and no caption.
pub(crate) fn bare_picker(
    ui: &mut Ui,
    (id, label): (&str, &str),
    current: &str,
    options: &[(String, String)],
    width: f32,
) -> Option<String> {
    let shown = options
        .iter()
        .find(|(v, _)| v == current)
        .map_or(current, |(_, s)| s.as_str());
    let mut picked = None;
    let out = egui::ComboBox::from_id_salt(id)
        .selected_text(RichText::new(shown).monospace())
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for (value, text) in options {
                if ui.selectable_label(value == current, text).clicked() {
                    picked = Some(value.clone());
                }
            }
        });
    let name = format!("{label}: {shown}");
    out.response
        .widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &name));
    picked
}
