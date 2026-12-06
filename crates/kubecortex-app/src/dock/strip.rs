//! The dock's tab strip (`.dock-tabs`): a tab per session, "New terminal", and "Hide terminal".

use super::context::{self, CHIP_MAX, TITLE_MAX};
use super::menu::{self, Choice};
use super::{Dock, DockEvent, STRIP_HEIGHT};
use crate::keymap::view::kbd;
use crate::shell::ContentCtx;
use crate::theme::icons;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use egui_phosphor::regular::{ARROWS_IN_SIMPLE, ARROWS_OUT_SIMPLE};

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
                if !dock.open
                    && let Some(found) = context::mismatch(dock, ctx)
                {
                    context::strip_notice(ui, dock, ctx, &found);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    hide_button(ui, dock, ctx);
                    if dock.open {
                        ui.add_space(10.0);
                        maximise_button(ui, dock, ctx);
                    }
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

/// One `.dt` per session, each with its cross (UXR-K1), or "No terminal sessions" (UXR-K5).
fn tabs(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    if dock.tabs.is_empty() {
        let words = format!("{}  No terminal sessions", icons::TERMINAL_WINDOW);
        ui.label(RichText::new(words).size(12.0).color(p.ink_3));
        return;
    }
    let mut pick = None;
    let mut chosen = None;
    for tab in &dock.tabs {
        let selected = dock.selected == Some(tab.id);
        let (context_name, context_color) = context::named(ctx, tab.kind().context());
        let mark = context_color.unwrap_or(p.ink_3);
        let full = tab.kind().title();
        let ended = menu::ended(dock, tab.id);
        let title = context::mid(
            context::title_without_context(&full, &context_name),
            TITLE_MAX,
        );
        let chip = context::mid(&context_name, CHIP_MAX);
        let look = Look {
            title: &title,
            chip: &chip,
            full: &full,
            mark,
            selected,
            ended,
        };
        let (response, x) = tab_button(ui, ctx, &look);
        let ended_words = if ended { ", session ended" } else { "" };
        let hint = format!("{full}, opened in {}{ended_words}", tab.kind().context().0);
        let response = response.on_hover_text(hint);
        if response.clicked_by(egui::PointerButton::Middle) || x.clicked() {
            chosen = Some(Choice::Close(tab.id));
        } else if response.clicked() {
            pick = Some(tab.id);
        }
        response.context_menu(|ui| {
            if let Some(choice) = menu::tab_menu(ui, dock, tab.id) {
                chosen = Some(choice);
                ui.close();
            }
        });
    }
    if let Some(id) = pick {
        dock.selected = Some(id);
        dock.focus_wanted = true;
    }
    if let Some(choice) = chosen {
        dock.choose(ui, choice);
    }
}

/// The side of the tab cross's hit area, in points (U28).
pub(super) const CROSS_HIT: f32 = 24.0;

/// How a tab is drawn.
struct Look<'a> {
    title: &'a str,
    /// The context's name, shortened from the middle, in the chip after the title.
    chip: &'a str,
    full: &'a str,
    mark: Color32,
    selected: bool,
    ended: bool,
}

/// The context chip (`.dctx19`): the name on a soft plate of the context's colour, `at` being the
/// middle of its left edge.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_chip(
    ui: &Ui,
    ctx: &ContentCtx<'_>,
    mark: Color32,
    (at, chip): (Pos2, std::sync::Arc<egui::Galley>),
) {
    let plate = Rect::from_min_size(
        Pos2::new(at.x, at.y - 8.0),
        Vec2::new(chip.size().x + 10.0, 16.0),
    );
    ui.painter().rect_filled(
        plate,
        CornerRadius::same(ctx.theme.radii.s),
        mark.gamma_multiply(0.14),
    );
    ui.painter().galley(
        Pos2::new(plate.left() + 5.0, plate.center().y - chip.size().y / 2.0),
        chip,
        mark,
    );
}

/// A tab: the context's colour mark, a grey dot when its session ended, the title, and a close
/// cross on every tab, named "Close {title}" (the mock's `aria-label`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tab_button(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    look: &Look<'_>,
) -> (egui::Response, egui::Response) {
    let p = ctx.theme.palette;
    let selected = look.selected;
    let ink = if selected { p.ink } else { p.ink_3 };
    let font = if selected {
        crate::theme::semibold_font(12.0)
    } else {
        FontId::proportional(12.0)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(look.title.to_owned(), font, ink);
    let dot = if look.ended { 12.0 } else { 0.0 };
    let chip =
        ui.painter()
            .layout_no_wrap(look.chip.to_owned(), FontId::proportional(10.5), look.mark);
    let chip_w = chip.size().x + 10.0;
    let size = Vec2::new(
        9.0 + 8.0 + 6.0 + dot + galley.size().x + 6.0 + chip_w + 9.0 + 18.0,
        24.0,
    );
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
    ui.painter().rect_filled(swatch, 2.0, look.mark);
    if look.ended {
        let at = Pos2::new(swatch.right() + 6.0 + 3.0, rect.center().y);
        ui.painter().circle_filled(at, 3.0, p.ink_3);
    }
    let galley_width = galley.size().x;
    ui.painter().galley(
        Pos2::new(
            swatch.right() + 6.0 + dot,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        ink,
    );
    let after = swatch.right() + 6.0 + dot + galley_width + 6.0;
    paint_chip(
        ui,
        ctx,
        look.mark,
        (Pos2::new(after, rect.center().y), chip),
    );
    let name = look.full;
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, name));
    let x = cross(ui, ctx, &response, rect, look);
    (response, x)
}

/// The tab's close cross: a 24 px hit area (U28) with a 16 px hover plate, named "Close {title}".
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn cross(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    response: &egui::Response,
    rect: Rect,
    look: &Look<'_>,
) -> egui::Response {
    let p = ctx.theme.palette;
    let selected = look.selected;
    let hit = Rect::from_center_size(
        Pos2::new(rect.right() - 13.0, rect.center().y),
        Vec2::splat(CROSS_HIT),
    );
    let at = Rect::from_center_size(hit.center(), Vec2::splat(16.0));
    let x = ui.interact(hit, response.id.with("close"), Sense::click());
    let color = if x.hovered() {
        p.ink
    } else if selected || response.hovered() {
        p.ink_3
    } else {
        p.ink_3.gamma_multiply(0.55)
    };
    if x.hovered() {
        ui.painter().rect_filled(at, 4, p.sheet_3);
    }
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        icons::X,
        FontId::proportional(11.0),
        color,
    );
    let label = format!("Close {}", look.full);
    x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    x.on_hover_text("Close (Ctrl+Shift+W, middle click)")
}

/// The `+` button and its menu: a local terminal, or a node shell on the selected node. With no
/// session open it says "New terminal" (UXR-K5).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn new_terminal(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let words = dock.tabs.is_empty().then(|| {
        ui.painter().layout_no_wrap(
            "New terminal".to_owned(),
            FontId::proportional(12.0),
            p.ink_2,
        )
    });
    let width = words.as_ref().map_or(26.0, |g| 26.0 + g.size().x + 6.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    if response.hovered() || words.is_some() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(ctx.theme.radii.s), p.sheet_2);
    }
    ui.painter().text(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        Align2::CENTER_CENTER,
        icons::PLUS,
        FontId::proportional(13.0),
        p.ink_3,
    );
    if let Some(galley) = words {
        let at = Pos2::new(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, p.ink_2);
    }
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

/// Maximise or Restore (UXR-K2), shown while the dock is open.
fn maximise_button(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    let (glyph, words, hint) = if dock.is_maximised() {
        (
            ARROWS_IN_SIMPLE,
            "Restore",
            "Restore the dock height (double-click the top edge)",
        )
    } else {
        (
            ARROWS_OUT_SIMPLE,
            "Maximise",
            "Maximise the dock (double-click the top edge)",
        )
    };
    let text = RichText::new(format!("{glyph}  {words}"))
        .size(12.0)
        .color(p.ink_2);
    let button = ui
        .add(egui::Button::new(text).frame(false))
        .on_hover_text(hint);
    if button.clicked() {
        dock.toggle_maximised();
    }
}
