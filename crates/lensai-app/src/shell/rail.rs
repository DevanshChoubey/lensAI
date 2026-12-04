//! The cluster rail (the mock's `renderRail`, CSS `.ri`, `.ring-av`): Home, one labelled tile per
//! context with a health ring, Add, and the Assistant, Theme and Settings items at the bottom.
//!
//! A tile's ring colour is a view-model value (`ContextView::status`); the rail never derives it
//! from cluster state (rule C5).

use super::sidebar::NOT_BUILT;
use super::status::RailHealth;
use super::{ContextView, ShellEvent};
use crate::menu::{self, Line};
use crate::theme::{self, CONTEXT_INK, Palette, Theme, icons};
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, Response, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};
use egui_phosphor::regular::{ARROW_SQUARE_IN, PLUS_SQUARE, X};
use lensai_core::ContextId;

/// Width of one item (`.ri{width:60px}`).
const ITEM_W: f32 = 60.0;
/// Height of an icon item: 6 + 30 + 4 + label 11 + 5 (`.ri` padding and gap).
const ICON_ITEM_H: f32 = 56.0;
/// Height of a context tile: 6 + 36 (ring) + 4 + label 11 + 5.
const CONTEXT_ITEM_H: f32 = 62.0;

/// What the rail asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RailAction {
    /// An event for the app.
    Event(ShellEvent),
    /// Open this context's Overview in a kept tab.
    OverviewTab(ContextId),
    /// Close every unpinned tab of this context.
    CloseTabs(ContextId),
}

/// What a press on a context's tile, or a choice in its menu (Y6), asks for.
fn tile_press(response: &Response, context: &ContextView, tabs: usize) -> Option<RailAction> {
    let id = || context.id.clone();
    if menu::wants_new_tab(response) {
        return Some(RailAction::OverviewTab(id()));
    }
    let show = || RailAction::Event(ShellEvent::ContextSelected(id()));
    let heading = super::group_strip::tabs_heading(&context.name, tabs);
    let chosen = menu::show(response, &heading, || {
        let name = lensai_core::middle_ellipsis(&context.name, 22);
        let overview = RailAction::OverviewTab(id());
        let keys = menu::NEW_TAB_KEYS;
        let mut lines = vec![
            Line::item(ARROW_SQUARE_IN, format!("Show {name}"), show()),
            Line::keyed(PLUS_SQUARE, "Open Overview in new tab", keys, overview),
        ];
        if tabs > 0 {
            let close = RailAction::CloseTabs(id());
            lines.push(Line::Separator);
            lines.push(Line::item(X, format!("Close all {name} tabs"), close));
        }
        lines
    });
    chosen.or_else(|| response.clicked().then(show))
}

/// Draws the rail into `ui` (already inside its 72 px panel). `current` is the open context.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    contexts: &[ContextView],
    current: Option<&ContextId>,
    tabs: &dyn Fn(&ContextId) -> usize,
) -> Vec<RailAction> {
    let mut events = Vec::new();
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        // Wave 22, Y4: the window's dots (or the room for the system's), above Home.
        super::window_frame::rail_dots(ui);
        icon_item(
            ui,
            theme,
            icons::HOUSE,
            "Home",
            "Home, across clusters",
            false,
            false,
        );
        separator(ui, &theme.palette);
        let footer_h = 3.0 * ICON_ITEM_H + 4.0;
        let top_h = (ui.available_height() - footer_h).max(CONTEXT_ITEM_H);
        // UXR-C4: only the tiles scroll; Home above and the bottom group stay pinned. The bar is
        // hidden (the rail is 72 px), so a fade marks each edge that has more beyond it.
        let output = ScrollArea::vertical()
            .id_salt("rail-tiles")
            .max_height(top_h)
            .min_scrolled_height(top_h)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    for (index, context) in contexts.iter().enumerate() {
                        let is_current = current == Some(&context.id);
                        let response = context_tile(ui, theme, index, context, is_current);
                        if is_current && newly_current(ui, &context.id) {
                            response.scroll_to_me(Some(Align::Center));
                        }
                        events.extend(tile_press(&response, context, tabs(&context.id)));
                    }
                    add_item(ui, &theme.palette);
                });
            });
        paint_fades(ui, &theme.palette, &scroll_edges(&output));
        // Wave 7 step 0 (docs/plans/wave-7.md, "lensai-app wiring") builds the assistant panel, so
        // this item moves from inert (it was drawn disabled, "Not built yet") to live, for that
        // reason and no other.
        if icon_item(
            ui,
            theme,
            icons::SPARKLE,
            "Assistant",
            "Assistant (Ctrl+I)",
            true,
            false,
        ) {
            events.push(RailAction::Event(ShellEvent::AssistantToggled));
        }
        let theme_clicked = icon_item(ui, theme, icons::CIRCLE_HALF, "Theme", "Theme", true, false);
        if theme_clicked {
            events.push(RailAction::Event(ShellEvent::ThemeToggled));
        }
        // Settings is built with the same step: the item opens the Settings screen.
        if icon_item(
            ui,
            theme,
            icons::GEAR,
            "Settings",
            "Settings (Ctrl+,)",
            true,
            false,
        ) {
            events.push(RailAction::Event(ShellEvent::SettingsRequested));
        }
    });
    events
}

fn separator(ui: &mut Ui, p: &Palette) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, p.line_2);
    ui.add_space(3.0);
}

/// Item background: raised card when current, a hover tint otherwise.
fn paint_item_bg(ui: &Ui, theme: &Theme, rect: Rect, current: bool, hovered: bool) {
    let p = &theme.palette;
    let painter = ui.painter();
    if current {
        let shadow = theme.shadows.sh_1.as_shape(rect, 12);
        painter.add(shadow);
        painter.rect_filled(rect, 12, p.sheet);
        painter.rect_stroke(rect, 12, Stroke::new(1.0, p.line), StrokeKind::Inside);
    } else if hovered {
        painter.rect_filled(rect, 12, p.sheet_3);
    }
}

/// An icon item with a label. Returns whether it was clicked. Disabled items say "Not built yet".
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn icon_item(
    ui: &mut Ui,
    theme: &Theme,
    glyph: &str,
    label: &str,
    tip: &str,
    enabled: bool,
    current: bool,
) -> bool {
    let p = &theme.palette;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ITEM_W, ICON_ITEM_H), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, current, label));
    if ui.is_rect_visible(rect) {
        paint_item_bg(ui, theme, rect, current, response.hovered() && enabled);
        let dim = if enabled { 1.0 } else { 0.5 };
        let glyph_color = if current { p.accent } else { p.ink_2 }.gamma_multiply(dim);
        let painter = ui.painter();
        painter.text(
            Pos2::new(rect.center().x, rect.top() + 6.0 + 15.0),
            Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(20.0),
            glyph_color,
        );
        label_text(ui, p, rect, label, dim, current);
    }
    finish(response, tip, enabled)
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn label_text(ui: &Ui, p: &Palette, rect: Rect, label: &str, dim: f32, current: bool) {
    let color = if current { p.ink } else { p.ink_2 }.gamma_multiply(dim);
    // One line, cut with an ellipsis at the tile's width (`.lb{max-width:56px;text-overflow:ellipsis}`).
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        FontId::proportional(10.5),
        color,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: 56.0,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    let galley = ui.painter().layout_job(job);
    let pos = Pos2::new(
        rect.center().x - galley.size().x / 2.0,
        rect.bottom() - 5.0 - galley.size().y,
    );
    ui.painter().galley(pos, galley, color);
}

fn finish(response: Response, tip: &str, enabled: bool) -> bool {
    if enabled {
        let clicked = response.clicked();
        response.on_hover_text(tip);
        clicked
    } else {
        response.on_hover_text(format!("{tip}: {NOT_BUILT}"));
        false
    }
}

/// The Add tile: a dashed square with a plus.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn add_item(ui: &mut Ui, p: &Palette) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ITEM_W, ICON_ITEM_H), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, false, "Add"));
    if ui.is_rect_visible(rect) {
        let square = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 6.0 + 15.0),
            Vec2::splat(30.0),
        );
        let stroke = Stroke::new(1.5, p.line_2);
        let corners = [
            square.left_top(),
            square.right_top(),
            square.right_bottom(),
            square.left_bottom(),
            square.left_top(),
        ];
        ui.painter()
            .add(Shape::dashed_line(&corners, stroke, 4.0, 3.0));
        ui.painter().text(
            square.center(),
            Align2::CENTER_CENTER,
            icons::PLUS,
            FontId::proportional(16.0),
            p.ink_2.gamma_multiply(0.5),
        );
        label_text(ui, p, rect, "Add", 0.5, false);
    }
    response.on_hover_text(format!("Add a context: {NOT_BUILT}"));
}

/// The ring colour for a health state; `None` for the unfilled grey ring.
pub(super) fn ring_color(p: &Palette, health: RailHealth) -> Option<Color32> {
    match health {
        RailHealth::Ok => Some(p.ok),
        RailHealth::Bad => Some(p.bad),
        RailHealth::Warn => Some(p.warn),
        RailHealth::NotOpened => None,
    }
}

/// The tip and accessible name of a tile: `staging-eu: live, protected`.
pub(super) fn tile_name(context: &ContextView) -> String {
    let protected = if context.protected { ", protected" } else { "" };
    format!("{}: {}{protected}", context.name, context.status.note)
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn context_tile(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    context: &ContextView,
    current: bool,
) -> Response {
    let p = &theme.palette;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ITEM_W, CONTEXT_ITEM_H), Sense::click());
    let name = tile_name(context);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, current, &name));
    if ui.is_rect_visible(rect) {
        paint_item_bg(ui, theme, rect, current, response.hovered());
        if current {
            // `.ri.ctx[aria-current]::before`: a bar in the context's colour on the rail's edge.
            let bar = Rect::from_min_max(
                Pos2::new(rect.left() - 6.0, rect.top() + 12.0),
                Pos2::new(rect.left() - 3.0, rect.bottom() - 12.0),
            );
            ui.painter().rect_filled(
                bar,
                egui::CornerRadius {
                    nw: 0,
                    ne: 3,
                    sw: 0,
                    se: 3,
                },
                context.color,
            );
        }
        paint_ring(ui, p, rect, context, current);
        if response.hovered() {
            ui.painter().text(
                Pos2::new(rect.right() - 5.0, rect.top() + 3.0),
                Align2::RIGHT_TOP,
                (index + 1).to_string(),
                FontId::proportional(9.0),
                p.ink_3,
            );
        }
        label_text(ui, p, rect, &context.rail, 1.0, current);
    }
    // The mock's tip, `mid(c.name, 40)` and the state; the kubeconfig name is the second line
    // when it differs (UXR-C1, C2).
    let protected = if context.protected { ", protected" } else { "" };
    let short = format!(
        "{}: {}{protected}",
        context.name_cut(40),
        context.status.note
    );
    let tip = if context.full == context.name {
        short
    } else {
        format!("{short}\n{}", context.full)
    };
    response.on_hover_text(tip)
}

/// Whether `id` became the current context since the rail last drew (so it is scrolled into view
/// once, not on every frame).
fn newly_current(ui: &Ui, id: &ContextId) -> bool {
    let key = egui::Id::new("rail-last-current");
    let last = ui.ctx().data(|d| d.get_temp::<String>(key));
    let changed = last.as_deref() != Some(id.0.as_str());
    if changed {
        ui.ctx().data_mut(|d| d.insert_temp(key, id.0.clone()));
    }
    changed
}

/// Which edges of a scroll area have content beyond them, and where the area is.
pub(super) struct Edges {
    /// The visible rectangle.
    pub(super) rect: Rect,
    /// Content is hidden above.
    pub(super) above: bool,
    /// Content is hidden below.
    pub(super) below: bool,
}

/// The edges of `output` that have more content beyond them.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn scroll_edges<R>(output: &egui::scroll_area::ScrollAreaOutput<R>) -> Edges {
    let hidden = output.content_size.y - output.inner_rect.height();
    Edges {
        rect: output.inner_rect,
        above: output.state.offset.y > 0.5,
        below: hidden - output.state.offset.y > 0.5,
    }
}

/// A 16 px fade from the panel colour at each edge that has more beyond it (UXR-C4, L5).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn paint_fades(ui: &Ui, p: &Palette, edges: &Edges) {
    const FADE: f32 = 16.0;
    let rect = edges.rect;
    let clear = p.chrome.gamma_multiply(0.0);
    let paint = |top: f32, from: Color32, to: Color32| {
        let band = Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(rect.width(), FADE));
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(band.left_top(), from);
        mesh.colored_vertex(band.right_top(), from);
        mesh.colored_vertex(band.left_bottom(), to);
        mesh.colored_vertex(band.right_bottom(), to);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        ui.painter().add(Shape::mesh(mesh));
    };
    if edges.above {
        paint(rect.top(), p.chrome, clear);
    }
    if edges.below {
        paint(rect.bottom() - FADE, clear, p.chrome);
    }
}

/// The 36 px ring with the badge inside, and the lock when protected (`.ring-av`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_ring(ui: &Ui, p: &Palette, rect: Rect, context: &ContextView, current: bool) {
    let ring = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 6.0 + 18.0),
        Vec2::splat(36.0),
    );
    let badge = ring.shrink(3.0);
    let painter = ui.painter();
    match ring_color(p, context.status.health) {
        Some(color) => {
            painter.rect_filled(ring, 12, color);
            // `box-shadow: 0 0 0 1.5px var(--chrome)` (the sheet when current) around the badge.
            let gap = if current { p.sheet } else { p.chrome };
            painter.rect_filled(badge.expand(1.5), 10, gap);
        }
        None => {
            painter.rect_stroke(ring, 12, Stroke::new(1.5, p.line_2), StrokeKind::Inside);
        }
    }
    painter.rect_filled(badge, 9, context.color);
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        &context.short,
        theme::semibold_font(11.0),
        CONTEXT_INK,
    );
    if context.protected {
        let lock = ring.right_bottom() + Vec2::new(-3.0, -3.0);
        painter.circle_filled(lock, 8.0, p.sheet);
        painter.circle_stroke(lock, 8.5, Stroke::new(1.0, p.line));
        painter.text(
            lock,
            Align2::CENTER_CENTER,
            icons::LOCK_SIMPLE,
            FontId::proportional(10.0),
            p.ink_2,
        );
    }
}
