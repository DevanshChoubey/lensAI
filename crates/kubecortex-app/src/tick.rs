//! The one checkbox of the app: square, with the same size, corner, tick and states everywhere
//! (Wave 23, the owner's request after the namespace list). Single-choice radio buttons and
//! segmented choices are other controls and keep their own look.

use crate::theme::Palette;
use egui::{
    Align2, Atom, AtomLayout, Atoms, CornerRadius, FontId, Id, IntoAtoms, Painter, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, vec2,
};
use egui_phosphor::regular::{CHECK, MINUS};

/// The side of the box (`.cb{width:16px;height:16px}`).
pub(crate) const SIDE: f32 = 16.0;
/// Its corner (`.cb{border-radius:4px}`).
const CORNER: u8 = 4;

/// Between the box and its words.
const GAP: f32 = 8.0;

/// What a checkbox says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Not ticked.
    Off,
    /// Ticked.
    On,
    /// A select-all box over rows of which only some are ticked.
    Part,
}

impl From<bool> for Mark {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// How the box answers the pointer and the keyboard.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    pub(crate) enabled: bool,
    pub(crate) hovered: bool,
    pub(crate) focused: bool,
}

/// A checkbox with its words beside it; a click on the words counts. True when it was clicked.
pub(crate) fn tick(ui: &mut Ui, p: &Palette, mark: impl Into<Mark>, words: &str) -> bool {
    show(ui, p, mark.into(), words, words).clicked()
}

/// [`tick`] with the words drawn apart from the name screen readers hear: a facet's value drawn
/// with its count in a column beside it, named "value (count)". True when it was clicked.
pub(crate) fn tick_named(
    ui: &mut Ui,
    p: &Palette,
    mark: impl Into<Mark>,
    words: &str,
    name: &str,
) -> bool {
    show(ui, p, mark.into(), words, name).clicked()
}

/// A checkbox without words, for a table cell; `name` is what a screen reader says.
pub(crate) fn tick_bare(ui: &mut Ui, p: &Palette, mark: impl Into<Mark>, name: &str) -> bool {
    show(ui, p, mark.into(), (), name).clicked()
}

fn show<'a>(
    ui: &mut Ui,
    p: &Palette,
    mark: Mark,
    words: impl IntoAtoms<'a>,
    name: &str,
) -> Response {
    let square = Id::new("kubecortex-tick");
    // As tall as any control, so the box is as easy to hit as a button.
    let side = ui.spacing().interact_size.y.max(SIDE);
    let mut atoms: Atoms<'a> = words.into_atoms();
    atoms.push_left(Atom::custom(square, vec2(SIDE, side)));
    let shown = AtomLayout::new(atoms)
        .sense(Sense::click())
        .min_size(Vec2::splat(side))
        .gap(GAP)
        .show(ui);
    let response = &shown.response;
    let enabled = ui.is_enabled();
    response.widget_info(|| match mark {
        Mark::Off => WidgetInfo::selected(WidgetType::Checkbox, enabled, false, name),
        Mark::On => WidgetInfo::selected(WidgetType::Checkbox, enabled, true, name),
        // No value: the accessibility tree then says "mixed".
        Mark::Part => WidgetInfo::labeled(WidgetType::Checkbox, enabled, name),
    });
    if let Some(rect) = shown.rect(square) {
        let look = Look {
            enabled,
            hovered: response.hovered(),
            focused: response.has_focus(),
        };
        let rect = Rect::from_center_size(rect.center(), Vec2::splat(SIDE));
        paint(ui.painter(), p, rect, mark, look);
    }
    shown.response
}

/// Paints the box into `rect`, for a row that takes the click itself.
pub(crate) fn paint(painter: &Painter, p: &Palette, rect: Rect, mark: Mark, look: Look) {
    let (fill, line) = match (mark, look.enabled) {
        (Mark::On | Mark::Part, true) => (p.accent, p.accent),
        (Mark::On | Mark::Part, false) => (p.ink_3, p.ink_3),
        (Mark::Off, false) => (p.sheet_2, p.line),
        (Mark::Off, true) if look.hovered => (p.sheet_2, p.accent),
        (Mark::Off, true) => (p.sheet, p.line_2),
    };
    let corner = CornerRadius::same(CORNER);
    let line = Stroke::new(1.5, line);
    painter.rect(rect, corner, fill, line, StrokeKind::Inside);
    if look.focused {
        let ring = Stroke::new(1.5, p.accent);
        let corner = CornerRadius::same(CORNER.saturating_add(2));
        painter.rect_stroke(rect.expand(2.0), corner, ring, StrokeKind::Outside);
    }
    let glyph = match mark {
        Mark::Off => return,
        Mark::On => CHECK,
        Mark::Part => MINUS,
    };
    let font = FontId::proportional(12.0);
    let ink = if look.enabled { p.accent_ink } else { p.sheet };
    painter.text(rect.center(), Align2::CENTER_CENTER, glyph, font, ink);
}

#[cfg(test)]
mod tests;
