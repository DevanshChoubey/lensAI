//! The Settings controls, drawn as the mock's `.set-row`, `.btn`, `.seg`, `.swatches` and
//! `.set-nav a`. Every disabled control says why (a hover text), and a pane that cannot apply a
//! setting draws it disabled instead of enabled and inert.

use crate::theme::{self, Theme};
use egui::{
    Color32, CornerRadius, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use lensai_core::SettingValue;

/// Why a control of a pane that is not built is off (the mock's own words).
pub(super) const LATER: &str = "It is built in a later wave.";

/// The mock's body line height (`13px * 1.45`) and small line height (`12px * 1.45`).
pub(crate) const BODY_LINE: f32 = 18.8;
/// See [`BODY_LINE`].
pub(crate) const SMALL_LINE: f32 = 17.4;

/// How a button is tinted (`.btn`, `.btn.primary`, `.btn.danger`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// `.btn`.
    Plain,
    /// `.btn.primary`.
    Primary,
    /// `.btn.danger`.
    Danger,
}

/// A name and its hint on the left (220 wide), the control on the right (`.set-row`).
pub(super) fn row(
    ui: &mut Ui,
    theme: &Theme,
    name: &str,
    hint: &str,
    control: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(14.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.vertical(|ui| {
            ui.set_width(220.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(
                RichText::new(name)
                    .line_height(Some(BODY_LINE))
                    .color(p.ink),
            );
            if !hint.is_empty() {
                ui.label(
                    RichText::new(hint)
                        .size(12.0)
                        .line_height(Some(SMALL_LINE))
                        .color(p.ink_3),
                );
            }
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            control(ui);
        });
    });
    ui.add_space(14.0);
    let y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    ui.painter()
        .hline(x, y, Stroke::new(1.0, theme.palette.line));
}

/// A line of secondary words (`.muted`).
pub(super) fn muted(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .line_height(Some(BODY_LINE))
            .color(theme.palette.ink_3),
    );
}

fn fade(colour: Color32, on: bool) -> Color32 {
    if on {
        colour
    } else {
        colour.gamma_multiply(0.5)
    }
}

/// A button (`.btn`): 30 high, weight 500. `kbd` draws a key chip after the label. `off` is the
/// reason the button is disabled; a disabled button only answers hover.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn button(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    kbd: Option<&str>,
    tone: Tone,
    off: Option<&str>,
) -> Response {
    let p = &theme.palette;
    let on = off.is_none();
    let (fill, border, ink) = match tone {
        Tone::Plain => (p.sheet, p.line_2, p.ink),
        Tone::Primary => (p.accent, p.accent, p.accent_ink),
        Tone::Danger => (p.sheet, p.line_2, p.bad),
    };
    let text =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::medium_font(13.0), fade(ink, on));
    let chip = kbd.map(|k| {
        ui.painter()
            .layout_no_wrap(k.to_owned(), theme::medium_font(11.0), fade(p.ink_2, on))
    });
    let chip_width = chip
        .as_ref()
        .map_or(0.0, |c| c.size().x.max(8.0) + 10.0 + 8.0);
    let size = vec2(text.size().x + 22.0 + chip_width, 30.0);
    let sense = if on { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let name = kbd.map_or_else(|| label.to_owned(), |k| format!("{label} ({k})"));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &name));
    let hovered = on && response.hovered();
    let fill = if hovered && tone != Tone::Primary {
        p.sheet_2
    } else {
        fill
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(theme.radii.m),
        fade(fill, on),
        Stroke::new(1.0, fade(border, on)),
        StrokeKind::Inside,
    );
    let mid = rect.center().y;
    ui.painter().galley(
        pos2(rect.min.x + 11.0, mid - text.size().y / 2.0),
        text.clone(),
        fade(ink, on),
    );
    if let Some(chip) = chip {
        let w = chip.size().x.max(8.0) + 10.0;
        let at = Rect::from_min_size(
            pos2(rect.min.x + 11.0 + text.size().x + 8.0, mid - 9.0),
            vec2(w, 18.0),
        );
        ui.painter().rect(
            at,
            CornerRadius::same(4),
            fade(p.sheet, on),
            Stroke::new(1.0, fade(p.line_2, on)),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            pos2(
                at.center().x - chip.size().x / 2.0,
                mid - chip.size().y / 2.0,
            ),
            chip,
            fade(p.ink_2, on),
        );
    }
    match off {
        Some(why) => response.on_hover_text(why),
        None => response.on_hover_cursor(egui::CursorIcon::PointingHand),
    }
}

/// One choice of a segmented control.
pub(crate) struct Item<'a> {
    /// The words.
    pub label: &'a str,
    /// Whether it is the current choice.
    pub pressed: bool,
    /// The reason it cannot be chosen, if it cannot.
    pub off: Option<&'a str>,
}

/// A segmented control (`.seg`). Returns the index clicked. `all_off` disables every choice with
/// that reason.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn seg_items(
    ui: &mut Ui,
    theme: &Theme,
    items: &[Item<'_>],
    all_off: Option<&str>,
) -> Option<usize> {
    let p = &theme.palette;
    let mut clicked = None;
    egui::Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (index, item) in items.iter().enumerate() {
                    let why = all_off.or(item.off);
                    let on = why.is_none();
                    let ink = fade(if item.pressed { p.ink } else { p.ink_2 }, on);
                    let galley = ui.painter().layout_no_wrap(
                        item.label.to_owned(),
                        theme::medium_font(13.0),
                        ink,
                    );
                    let size = vec2(galley.size().x + 20.0, 24.8);
                    let sense = if on { Sense::click() } else { Sense::hover() };
                    let (rect, response) = ui.allocate_exact_size(size, sense);
                    response.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Button, on, item.pressed, item.label)
                    });
                    if item.pressed {
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(5),
                            fade(p.sheet, on),
                            Stroke::new(1.0, fade(p.line, on)),
                            StrokeKind::Inside,
                        );
                    }
                    let ink = if on && response.hovered() { p.ink } else { ink };
                    ui.painter().galley(
                        pos2(
                            rect.center().x - galley.size().x / 2.0,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        ink,
                    );
                    if on && response.clicked() && !item.pressed {
                        clicked = Some(index);
                    }
                    match why {
                        Some(why) => {
                            response.on_hover_text(why);
                        }
                        None => {
                            response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        }
                    }
                }
            });
        });
    clicked
}

/// A segmented choice of a typed setting. A choice in `off` is disabled with its reason; `all_off`
/// disables the whole control. `current` of `None` presses nothing.
pub(super) fn seg<T: SettingValue + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    current: Option<T>,
    off: &[(T, &'static str)],
    all_off: Option<&str>,
) -> Option<T> {
    let items: Vec<Item<'_>> = T::ALL
        .iter()
        .map(|choice| Item {
            label: choice.label(),
            pressed: current == Some(*choice),
            off: off.iter().find(|(c, _)| c == choice).map(|(_, why)| *why),
        })
        .collect();
    seg_items(ui, theme, &items, all_off).and_then(|i| T::ALL.get(i).copied())
}

/// What a theme swatch shows.
#[derive(Debug, Clone, Copy)]
pub(super) enum Swatch {
    /// One colour.
    Solid(Color32),
    /// Left half and right half.
    Split(Color32, Color32),
}

/// A theme swatch button (`.swatches button`): a small square and the name.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn swatch_button(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    swatch: Swatch,
    pressed: bool,
    off: Option<&str>,
) -> Response {
    let p = &theme.palette;
    let on = off.is_none();
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::medium_font(13.0), fade(p.ink, on));
    let size = vec2(galley.size().x + 20.0 + 14.0 + 6.0, 32.8);
    let sense = if on { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, on, pressed, label));
    if pressed {
        ui.painter().rect_filled(
            rect.expand(3.0),
            CornerRadius::same(theme.radii.m + 3),
            fade(p.accent_soft, on),
        );
    }
    ui.painter().rect(
        rect,
        CornerRadius::same(theme.radii.m),
        fade(p.sheet, on),
        Stroke::new(1.0, fade(if pressed { p.accent } else { p.line_2 }, on)),
        StrokeKind::Inside,
    );
    let box_at = Rect::from_min_size(
        pos2(rect.min.x + 10.0, rect.center().y - 7.0),
        vec2(14.0, 14.0),
    );
    paint_swatch(ui, box_at, swatch, p.line, on);
    ui.painter().galley(
        pos2(box_at.max.x + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fade(p.ink, on),
    );
    match off {
        Some(why) => response.on_hover_text(why),
        None => response.on_hover_cursor(egui::CursorIcon::PointingHand),
    }
}

fn paint_swatch(ui: &Ui, at: Rect, swatch: Swatch, line: Color32, on: bool) {
    let radius = CornerRadius::same(4);
    match swatch {
        Swatch::Solid(c) => {
            ui.painter().rect_filled(at, radius, fade(c, on));
        }
        Swatch::Split(left, right) => {
            ui.painter().rect_filled(at, radius, fade(right, on));
            let half = Rect::from_min_max(at.min, pos2(at.center().x, at.max.y));
            ui.painter().rect_filled(
                half,
                CornerRadius {
                    nw: 4,
                    sw: 4,
                    ne: 0,
                    se: 0,
                },
                fade(left, on),
            );
        }
    }
    ui.painter().rect_stroke(
        at,
        radius,
        Stroke::new(1.0, fade(line, on)),
        StrokeKind::Inside,
    );
}

/// One entry of the settings nav (`.set-nav a`): the icon, the title, a raised look when current.
/// The icon is a Phosphor glyph.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn nav_item(ui: &mut Ui, theme: &Theme, icon: &str, title: &str, current: bool) -> bool {
    let p = &theme.palette;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.8), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, current, title));
    if current {
        ui.painter().rect(
            rect,
            CornerRadius::same(theme.radii.m),
            p.sheet_2,
            Stroke::new(1.0, p.line),
            StrokeKind::Inside,
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.radii.m), p.sheet_2);
    }
    let icon_colour = if current { p.accent } else { p.ink_3 };
    let glyph = ui.painter().layout_no_wrap(
        icon.to_owned(),
        egui::FontId::proportional(15.0),
        icon_colour,
    );
    let mid = rect.center().y;
    ui.painter().galley(
        pos2(rect.min.x + 10.0, mid - glyph.size().y / 2.0),
        glyph,
        icon_colour,
    );
    let (font, ink) = if current {
        (theme::medium_font(13.0), p.ink)
    } else {
        (egui::FontId::proportional(13.0), p.ink_2)
    };
    let text = ui.painter().layout_no_wrap(title.to_owned(), font, ink);
    ui.painter().galley(
        pos2(rect.min.x + 33.0, mid - text.size().y / 2.0),
        text,
        ink,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Buttons side by side, centred in the available width (the lock card's pair). Each entry is
/// the label, the tone and the reason it is off. Returns the index pressed.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn centred_buttons(
    ui: &mut Ui,
    theme: &Theme,
    items: &[(&str, Tone, Option<&str>)],
) -> Option<usize> {
    let gap = 8.0;
    let mut total = 0.0;
    for (index, (label, _, _)) in items.iter().enumerate() {
        if index > 0 {
            total += gap;
        }
        let text = ui.painter().layout_no_wrap(
            (*label).to_owned(),
            theme::medium_font(13.0),
            Color32::WHITE,
        );
        total += text.size().x + 22.0;
    }
    let mut pressed = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
        for (index, (label, tone, off)) in items.iter().enumerate() {
            if button(ui, theme, label, None, *tone, *off).clicked() {
                pressed = Some(index);
            }
        }
    });
    pressed
}
