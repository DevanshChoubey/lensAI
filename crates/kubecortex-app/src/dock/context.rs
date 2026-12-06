//! A terminal knows the context it was opened in (U3). This module words that for the tab's
//! chip, for the collapsed strip and for the open dock when the screen is on another context, and
//! shortens names from the middle (U30) so the context stays readable.

use super::{Dock, DockEvent};
use crate::shell::ContentCtx;
use crate::theme::icons;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::ContextId;

/// The longest tab title, in characters, before it is shortened from the middle (`mid(txt, 24)`).
pub(super) const TITLE_MAX: usize = 24;
/// The longest context name in a tab's chip (`mid(tc.name, 18)`).
pub(super) const CHIP_MAX: usize = 18;

/// `text` shortened from the middle to at most `max` characters, the ends kept and an ellipsis
/// between: `payments-gateway-eu` is `payments-g…eway-eu`. Text that fits is returned whole.
pub(super) fn mid(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_owned();
    }
    let keep = max.saturating_sub(1);
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let start: String = chars.iter().take(head).collect();
    let end: String = chars.iter().skip(chars.len() - tail).collect();
    format!("{start}…{end}")
}

/// A tab's title without the trailing `: {context}` the chip already says (`kubectl: staging-eu`
/// is `kubectl` beside a `staging-eu` chip).
pub(super) fn title_without_context<'a>(title: &'a str, context: &str) -> &'a str {
    title
        .strip_suffix(context)
        .and_then(|rest| rest.strip_suffix(": "))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(title)
}

/// The collapsed strip's words: "Terminal on staging-eu, not prod-payments".
pub(super) fn strip_words(on: &str, viewing: &str) -> String {
    format!("Terminal on {on}, not {viewing}")
}

/// The open dock's notice.
pub(super) fn notice_words(on: &str, viewing: &str) -> String {
    format!(
        "This terminal is on {on}. You are viewing {viewing}. Commands typed here run against {on}."
    )
}

/// The button's words: "Switch to a prod-payments terminal".
pub(super) fn switch_words(viewing: &str) -> String {
    format!("Switch to a {viewing} terminal")
}

/// The selected terminal's context when it is not the one the screen shows.
pub(super) struct Mismatch {
    /// The name of the terminal's context.
    pub on: String,
    /// The name of the context on the screen.
    pub viewing: String,
    /// The terminal's context colour.
    pub color: Color32,
}

/// The context's name and colour as the app lists it; an unlisted context is named by its id.
pub(super) fn named(ctx: &ContentCtx<'_>, id: &ContextId) -> (String, Option<Color32>) {
    ctx.view
        .contexts
        .iter()
        .find(|c| &c.id == id)
        .map_or_else(|| (id.0.clone(), None), |c| (c.name.clone(), Some(c.color)))
}

/// Whether the selected tab runs against another context than the screen shows. No selected tab,
/// or no context open, is no mismatch.
pub(super) fn mismatch(dock: &Dock, ctx: &ContentCtx<'_>) -> Option<Mismatch> {
    let viewing = ctx.context()?;
    let tab = dock.tabs.iter().find(|t| Some(t.id) == dock.selected)?;
    let on = tab.kind().context();
    if on == &viewing.id {
        return None;
    }
    let (name, color) = named(ctx, on);
    Some(Mismatch {
        on: name,
        viewing: viewing.name.clone(),
        color: color.unwrap_or(ctx.theme.palette.ink_3),
    })
}

/// The open dock's notice, when the selected terminal is on another context than the screen.
pub(super) fn body_notice_if_any(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    if let Some(found) = mismatch(dock, ctx) {
        body_notice(ui, dock, ctx, &found);
    }
}

/// The collapsed strip's line with Switch (`.dmis19`). Pressing Switch opens a terminal on the
/// screen's context and leaves this one open.
pub(super) fn strip_notice(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>, found: &Mismatch) {
    let p = ctx.theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, found.color))
        .corner_radius(CornerRadius::same(ctx.theme.radii.s))
        .inner_margin(Margin::symmetric(8, 1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(icons::WARNING).size(12.0).color(found.color));
            ui.label(
                RichText::new(strip_words(&found.on, &found.viewing))
                    .size(12.0)
                    .color(p.ink),
            );
            if ui.small_button("Switch").clicked() {
                dock.events.push(DockEvent::NewLocal);
            }
        });
}

/// The open dock's notice in the terminal's context colour, above the terminal.
pub(super) fn body_notice(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>, found: &Mismatch) {
    let p = ctx.theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, found.color))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(icons::WARNING).size(13.0).color(found.color));
                ui.label(
                    RichText::new(notice_words(&found.on, &found.viewing))
                        .size(12.0)
                        .color(p.ink),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(switch_words(&found.viewing)).clicked() {
                        dock.events.push(DockEvent::NewLocal);
                    }
                });
            });
        });
}

impl Dock {
    /// Remembers the context the screen shows, so `Ctrl+J` can pick that context's terminal.
    pub(super) fn note_screen(&mut self, id: Option<ContextId>) {
        self.screen = id;
    }

    /// The most recently opened tab of the screen's context, if there is one.
    pub(super) fn latest_on_screen(&self) -> Option<super::TabId> {
        let on = self.screen.as_ref()?;
        self.tabs
            .iter()
            .rev()
            .find(|tab| tab.kind().context() == on)
            .map(|tab| tab.id)
    }
}
