//! The dock's tab strip (`.dock-tabs`): a tab per session, "New terminal", and "Hide terminal".

use super::{Dock, DockEvent, STRIP_HEIGHT};
use crate::keymap::view::kbd;
use crate::shell::ContentCtx;
use crate::theme::icons;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};

/// The longest tab title, in characters, before it is shortened (`t.label.length>34`).
const TITLE_MAX: usize = 34;

/// A title shortened to fit a tab, with an ellipsis.
fn shorten(title: &str) -> String {
    if title.chars().count() <= TITLE_MAX {
        return title.to_owned();
    }
    let head: String = title.chars().take(TITLE_MAX - 2).collect();
    format!("{head}…")
}

/// Draws the strip and records what was pressed.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let rect = Frame::new()
        .fill(p.sheet)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_height(STRIP_HEIGHT - 9.0);
            ui.set_width(ui.available_width());
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                tabs(ui, dock, ctx);
                new_terminal(ui, dock, ctx);
                notes(ui, dock, ctx);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    hide_button(ui, dock, ctx);
                });
            });
        })
        .response
        .rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, p.line),
    );
    ui.painter()
        .hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.line));
}

/// One `.dt` per session.
fn tabs(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let mut pick = None;
    let mut close = None;
    for tab in &dock.tabs {
        let selected = dock.selected == Some(tab.id);
        let mark = ctx
            .view
            .contexts
            .iter()
            .find(|c| &c.id == tab.kind().context())
            .map_or(p.ink_3, |c| c.color);
        let title = shorten(&tab.kind().title());
        let hint = format!("Opened in {}", tab.kind().context().0);
        let (response, x) = tab_button(ui, ctx, &title, mark, selected);
        let response = response.on_hover_text(hint);
        if response.clicked() {
            pick = Some(tab.id);
        }
        if x.is_some_and(|x| x.clicked()) {
            close = Some(tab.id);
        }
    }
    if let Some(id) = pick {
        dock.selected = Some(id);
        dock.focus_wanted = true;
    }
    if let Some(id) = close {
        dock.close(id);
    }
}

/// A tab: the context's colour mark, the title, and (selected) a close cross.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tab_button(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    title: &str,
    mark: Color32,
    selected: bool,
) -> (egui::Response, Option<egui::Response>) {
    let p = ctx.theme.palette;
    let ink = if selected { p.ink } else { p.ink_3 };
    let font = if selected {
        crate::theme::semibold_font(12.0)
    } else {
        FontId::proportional(12.0)
    };
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, ink);
    let cross = if selected { 18.0 } else { 0.0 };
    let size = Vec2::new(9.0 + 8.0 + 6.0 + galley.size().x + 9.0 + cross, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if selected || response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(ctx.theme.radii.s), p.sheet_2);
    }
    if selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(ctx.theme.radii.s),
            Stroke::new(1.0, p.line),
            egui::StrokeKind::Inside,
        );
    }
    let swatch = Rect::from_center_size(
        Pos2::new(rect.left() + 9.0 + 4.0, rect.center().y),
        Vec2::splat(8.0),
    );
    ui.painter().rect_filled(swatch, 2.0, mark);
    ui.painter().galley(
        Pos2::new(
            swatch.right() + 6.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        ink,
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, title));
    let x = selected.then(|| {
        let at = Rect::from_center_size(
            Pos2::new(rect.right() - 13.0, rect.center().y),
            Vec2::splat(16.0),
        );
        let x = ui.interact(at, response.id.with("close"), Sense::click());
        let color = if x.hovered() { p.ink } else { p.ink_3 };
        ui.painter().text(
            at.center(),
            Align2::CENTER_CENTER,
            icons::X,
            FontId::proportional(11.0),
            color,
        );
        x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close terminal tab"));
        x
    });
    (response, x)
}

/// The `+` button and its menu: a local terminal, or a node shell on the selected node.
fn new_terminal(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(ctx.theme.radii.s), p.sheet_2);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icons::PLUS,
        FontId::proportional(13.0),
        p.ink_3,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "New terminal"));
    let response = response.on_hover_text("New terminal");
    let node = dock.node.clone();
    let have_context = ctx.context().is_some();
    let mut events = Vec::new();
    egui::Popup::menu(&response).show(|ui| {
        let local = match ctx.context() {
            Some(c) => format!("Local terminal in {}", c.name),
            None => "Local terminal".to_owned(),
        };
        if ui
            .add_enabled(have_context, egui::Button::new(local))
            .clicked()
        {
            events.push(DockEvent::NewLocal);
            ui.close();
        }
        let label = match &node {
            Some(name) => format!("Node shell on {name}"),
            None => "Node shell (select a node first)".to_owned(),
        };
        if ui
            .add_enabled(node.is_some() && have_context, egui::Button::new(label))
            .clicked()
            && let Some(name) = node.clone()
        {
            events.push(DockEvent::NewNodeShell(name));
            ui.close();
        }
    });
    dock.events.extend(events);
}

/// The marker for output that was dropped (rule D3), a refused input, and the answer to a closed
/// node shell's pod, next to the tabs.
fn notes(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let selected = dock.tabs.iter().find(|t| Some(t.id) == dock.selected);
    if let Some(tab) = selected {
        if tab.dropped() > 0 {
            ui.label(
                RichText::new(format!("Dropped {} bytes of output", tab.dropped()))
                    .size(12.0)
                    .color(p.warn),
            );
        }
        if let Some(error) = tab.input_error() {
            ui.label(
                RichText::new(super::body::refusal(error))
                    .size(12.0)
                    .color(p.bad),
            );
        }
    }
    if let Some(note) = dock.notes.last() {
        let color = if note.failed { p.bad } else { p.ink_2 };
        ui.label(RichText::new(&note.text).size(12.0).color(color));
        let last = dock.notes.len() - 1;
        if ui.small_button("Dismiss").clicked() {
            dock.dismiss_note(last);
        }
    }
}

/// `Hide terminal  Ctrl J`, or `Show terminal  Ctrl J` when only the strip is on show.
fn hide_button(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let (glyph, words) = if dock.open {
        (icons::CARET_DOWN, "Hide terminal")
    } else {
        (icons::TERMINAL_WINDOW, "Show terminal")
    };
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            kbd(ui, &p, "Ctrl J");
            ui.label(RichText::new(words).size(12.0).color(p.ink_2));
            ui.label(RichText::new(glyph).size(12.0).color(p.ink_2));
        })
        .response;
    let click = ui.interact(response.rect, response.id.with("hide"), Sense::click());
    click.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words));
    if click.clicked() {
        dock.toggle();
    }
}
