//! The namespace of a row. When its watch dropped while the other namespaces in scope are live, the
//! row says how old it is after the namespace (Wave 23, Z4): "payments as of 14:05".

use super::link_cell;
use crate::shell::parts::{Odd, odd_now};
use crate::theme::{Palette, Theme};
use egui::{Context, FontId, RichText, Ui};
use egui_phosphor::regular::CLOCK;

/// The least a namespace's name gets beside the words; with less room the mark is a clock.
const NAME_MIN: f32 = 60.0;
const SIZE: f32 = 11.5;

/// How old the rows of `namespace` are, when that is not how old the list is.
pub(super) fn as_of(ctx: &Context, namespace: &str) -> Option<String> {
    match odd_now(ctx, namespace)? {
        Odd::Stale(at) => Some(format!("as of {at}")),
        Odd::NoAccess | Odd::NotRead | Odd::InPart | Odd::Connecting => None,
    }
}

/// Whether a row of `namespace` is the last state seen, in a list that is `live` or not. In a list
/// whose namespaces differ only the rows of the stale ones are.
pub(super) fn is_old(ctx: &Context, namespace: &str, live: bool) -> bool {
    !live && (!crate::shell::parts::differ_now(ctx) || as_of(ctx, namespace).is_some())
}

/// A namespace's name as a link that scopes to it, with its menu (Y6). True when clicked.
pub(super) fn namespace_link(ui: &mut Ui, theme: &Theme, name: &str) -> bool {
    with_age(ui, &theme.palette, name, |ui| {
        let response = link_cell(ui, theme, name);
        crate::menu::namespace(&response, name, false)
    })
}

/// Draws a namespace's cell with `name`, then how old its rows are when that differs.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn with_age<R>(
    ui: &mut Ui,
    p: &Palette,
    namespace: &str,
    name: impl FnOnce(&mut Ui) -> R,
) -> R {
    let Some(words) = as_of(ui.ctx(), namespace) else {
        return name(ui);
    };
    let room = ui.available_width();
    let width = |text: &str| {
        let font = FontId::proportional(SIZE);
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, p.warn);
        galley.size().x + 6.0
    };
    let (shown, taken) = if room - width(&words) >= NAME_MIN {
        (words.as_str(), width(&words))
    } else {
        (CLOCK, width(CLOCK))
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let size = egui::vec2((room - taken).max(0.0), ui.available_height());
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let out = ui.allocate_ui_with_layout(size, layout, name).inner;
        let mark = RichText::new(shown).size(SIZE).color(p.warn);
        ui.add(egui::Label::new(mark).selectable(false).extend())
            .on_hover_text(format!("{namespace} stopped updating; this row is {words}"));
        out
    })
    .inner
}
