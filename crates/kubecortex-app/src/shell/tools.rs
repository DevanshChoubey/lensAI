//! The tools at the right end of the top bar: search, the terminal, the assistant and (where the app
//! draws them) the window buttons' pill.

use super::tabs::TabAction;
use super::{bar, window_frame};
use crate::theme::{Theme, icons};
use egui::{Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};

/// The window buttons' pill (Linux and Windows), the assistant and terminal icons and the
/// search button, drawn from the right edge inwards: the assistant first, so the terminal sits at
/// its left (the mock's order).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn right_tools(
    ui: &mut Ui,
    theme: &Theme,
    (dock_open, assistant_open): (bool, bool),
    actions: &mut Vec<TabAction>,
) {
    ui.spacing_mut().item_spacing.x = 6.0;
    window_frame::right_buttons(ui, theme);
    if window_frame::buttons_at_right(ui.ctx()) {
        // `.wctl-r{margin-left:8px}`: 2 more than the tools' own gap.
        ui.add_space(2.0);
    }
    let assistant = (icons::SPARKLE, "Assistant (Ctrl+I)", "Assistant");
    if tool(ui, theme, assistant, assistant_open).clicked() {
        actions.push(TabAction::Assistant);
    }
    let terminal = (icons::TERMINAL_WINDOW, "Terminal (Ctrl+J)", "Terminal");
    if tool(ui, theme, terminal, dock_open).clicked() {
        actions.push(TabAction::Dock);
    }
    let p = &theme.palette;
    // `.find-btn`: the icon and the key; the words are its tooltip and name. A narrow window with
    // the window buttons' pill has no room for the key.
    let keyed = !bar::compact(ui.ctx()) || !window_frame::buttons_at_right(ui.ctx());
    let width = if keyed { 84.0 } else { 30.0 };
    let (rect, search) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    round_fill(ui, theme, rect, (search.hovered(), false));
    ui.painter().text(
        Pos2::new(rect.left() + 15.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icons::MAGNIFYING_GLASS,
        egui::FontId::proportional(15.0),
        p.ink_2,
    );
    if keyed {
        crate::keymap::view::paint_kbd_trailing(ui, p, rect, "Ctrl K");
    }
    let words = "Search pods, kinds, commands";
    search.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words));
    if search.on_hover_text(format!("{words} (Ctrl+K)")).clicked() {
        actions.push(TabAction::OpenPalette);
    }
}

/// The raised round fill of a button in the bar.
fn round_fill(ui: &Ui, theme: &Theme, rect: Rect, (hovered, pressed): (bool, bool)) {
    let p = &theme.palette;
    let radius = egui::CornerRadius::same(theme.radii.pill);
    let fill = if pressed {
        p.accent_soft
    } else if hovered {
        p.sheet_2
    } else {
        p.sheet
    };
    ui.painter().add(theme.shadows.sh_1.as_shape(rect, radius));
    ui.painter().rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, p.line),
        StrokeKind::Inside,
    );
}

/// A round tool icon in the bar (the terminal's `data-act="dock"` and the assistant's), tinted
/// while what it shows is open (`aria-pressed`).
fn tool(
    ui: &mut Ui,
    theme: &Theme,
    (glyph, tip, label): (&str, &str, &str),
    pressed: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    round_fill(ui, theme, rect, (response.hovered(), pressed));
    let p = &theme.palette;
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(16.0),
        if pressed { p.accent } else { p.ink_2 },
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, pressed, label));
    response.on_hover_text(tip)
}
