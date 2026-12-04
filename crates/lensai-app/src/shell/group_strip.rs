//! The label that leads a context's group of tabs (Wave 21 X1, X3, X4, X5; the mock's `.tglab`):
//! the context's colour bar and name, a lock when it is protected, and "paused" when its watches
//! are paused. The active context's label is bold. A click shows the context; a right click opens
//! "Show <ctx>" and "Close all <ctx> tabs".

use super::tabs::{GroupBar, Routed, TabAction};
use super::{ClockZone, fit, format_hms};
use crate::theme::{self, Theme};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Ui, Vec2};
use egui::{WidgetInfo, WidgetType};
use egui_phosphor::regular::{LOCK_SIMPLE, PAUSE};

/// The space between two groups: the gap, the 1 point divider and the gap (`.tgrp + .tgrp`).
pub(super) const SEPARATOR: f32 = 13.0;
/// The label's height (`.tglab{height:26px}`).
const HEIGHT: f32 = 26.0;
/// The widest the name is drawn (`mid(c.name, 20)`, in points here).
const NAME_MAX: f32 = 150.0;
/// The label's left padding, the colour bar's width and the gap after it.
const PAD_LEFT: f32 = 7.0;
const BAR_WIDTH: f32 = 3.0;
const BAR_GAP: f32 = 6.0;
/// The label's right padding.
const PAD_RIGHT: f32 = 8.0;
/// The lock or pause glyph's width and the gap before it.
const GLYPH: f32 = 12.0;
const GLYPH_GAP: f32 = 6.0;
const SIZE: f32 = 11.5;

/// A label measured: the name as it is cut to fit, and the label's width.
pub(super) struct Measured {
    name: String,
    /// The label's width in points.
    pub(super) width: f32,
}

fn name_font(active: bool) -> FontId {
    if active {
        theme::semibold_font(SIZE)
    } else {
        FontId::proportional(SIZE)
    }
}

fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER)
        .size()
        .x
}

/// How wide `group`'s label is. `None` for a group with no label (no context is open yet).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn measure(ui: &Ui, group: &GroupBar<'_>) -> Option<Measured> {
    let label = group.label.as_ref()?;
    let font = name_font(group.active);
    let name = fit::mid_fit(ui.painter(), &label.name, &font, NAME_MAX);
    let mut width = PAD_LEFT + BAR_WIDTH + BAR_GAP + text_width(ui, &name, font) + PAD_RIGHT;
    if label.protected {
        width += GLYPH_GAP + GLYPH;
    }
    if group.paused {
        width += GLYPH_GAP + GLYPH + 3.0 + text_width(ui, PAUSED, FontId::proportional(SIZE));
    }
    Some(Measured { name, width })
}

/// The word on a paused group's label.
pub(super) const PAUSED: &str = "paused";

/// The words under the pause: why, and when (never a number from a live watch).
pub(super) fn paused_tip(group: &GroupBar<'_>, zone: ClockZone) -> String {
    let when = group
        .paused_since
        .map_or_else(String::new, |at| format!(" at {}", format_hms(at, zone)));
    format!(
        "Watches paused{when}: not viewed for 10 min. They resume when you open one of these tabs."
    )
}

/// The label's accessible name (the mock's `aria-label`).
pub(super) fn aria(group: &GroupBar<'_>) -> String {
    let name = group.label.as_ref().map_or("", |l| l.name.as_str());
    let count = group.tabs.len();
    let tabs = if count == 1 { "tab" } else { "tabs" };
    let paused = if group.paused { ", watches paused" } else { "" };
    format!("Cluster {name}, {count} {tabs}{paused}")
}

/// Draws the label at the current place and reports a click or a menu choice.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn draw(
    ui: &mut Ui,
    theme: &Theme,
    group: &GroupBar<'_>,
    measured: &Measured,
    zone: ClockZone,
    actions: &mut Vec<Routed>,
) {
    let Some(label) = group.label.as_ref() else {
        return;
    };
    let p = &theme.palette;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(measured.width, HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, aria(group)));
    let hovered = response.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(theme.radii.s), p.sheet_2);
    }
    let bar = Rect::from_center_size(
        Pos2::new(rect.left() + PAD_LEFT + BAR_WIDTH / 2.0, rect.center().y),
        Vec2::new(BAR_WIDTH, 14.0),
    );
    painter.rect_filled(bar, 2, label.color);
    let ink = if group.active {
        p.ink
    } else if hovered {
        p.ink_2
    } else {
        p.ink_3
    };
    let mut x = rect.left() + PAD_LEFT + BAR_WIDTH + BAR_GAP;
    let font = name_font(group.active);
    let galley = painter.layout_no_wrap(measured.name.clone(), font, ink);
    let name_width = galley.size().x;
    painter.galley(
        Pos2::new(x, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    x += name_width;
    let glyph = |x: f32, text: &str, ink: Color32| {
        painter.text(
            Pos2::new(x + GLYPH / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(SIZE),
            ink,
        );
    };
    if label.protected {
        x += GLYPH_GAP;
        glyph(x, LOCK_SIMPLE, p.ink_3);
        x += GLYPH;
    }
    if group.paused {
        x += GLYPH_GAP;
        glyph(x, PAUSE, p.warn);
        x += GLYPH + 3.0;
        painter.text(
            Pos2::new(x, rect.center().y),
            Align2::LEFT_CENTER,
            PAUSED,
            FontId::proportional(SIZE),
            p.warn,
        );
    }
    let tip = if group.paused {
        format!("{}\n{}", label.full, paused_tip(group, zone))
    } else {
        label.full.clone()
    };
    let response = response.on_hover_text(format!(
        "{tip}\nClick to show this cluster; right-click for its tabs"
    ));
    if response.clicked() {
        actions.push(Routed::of(group, TabAction::ShowGroup));
    }
    response.context_menu(|ui| {
        if let Some(action) = menu(ui, group) {
            actions.push(Routed::of(group, action));
            ui.close();
        }
    });
}

/// The group menu (X4): "Show <ctx>" and "Close all <ctx> tabs".
fn menu(ui: &mut Ui, group: &GroupBar<'_>) -> Option<TabAction> {
    let label = group.label.as_ref()?;
    let count = group.tabs.len();
    let tabs = if count == 1 { "tab" } else { "tabs" };
    ui.label(
        RichText::new(format!("{} · {count} {tabs}", label.name))
            .size(11.5)
            .weak(),
    );
    let name = lensai_core::middle_ellipsis(&label.name, 22);
    let mut chosen = None;
    if ui
        .button(format!(
            "{}  Show {name}",
            egui_phosphor::regular::ARROW_SQUARE_IN
        ))
        .clicked()
    {
        chosen = Some(TabAction::ShowGroup);
    }
    if ui
        .button(format!(
            "{}  Close all {name} tabs",
            egui_phosphor::regular::X
        ))
        .clicked()
    {
        chosen = Some(TabAction::CloseGroup);
    }
    chosen
}
