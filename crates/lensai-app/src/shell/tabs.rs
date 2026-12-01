//! The tab bar (the mock's `renderTabs`): one tab per open screen, each marked with the active
//! context's colour, and the search and tool buttons on the right.
//!
//! UX recheck (`docs/plans/ux-recheck.md`):
//! - T1: every tab has a close cross, faint at rest and full ink on hover or when selected, drawn
//!   over the tab's fill. Middle click closes a tab.
//! - T2: tabs shrink to 112 points ([`super::tab_fit`]); past that the strip scrolls, with
//!   chevrons and an "All tabs (N)" list. The wheel scrolls the strip, and the selected tab is
//!   scrolled into view when it changes.
//! - T4: right click opens the tab menu ([`super::tab_menu`]). T5: a preview tab's label is
//!   italic, and a double click keeps it. T6: a pinned tab shows a pin instead of the cross.
//!   T7: a tab can be dragged to a new place. T8: every tab has a tooltip with its full label and
//!   the context's full name.
//!
//! The terminal icon shows and hides the dock (task W). The assistant icon shows and hides the
//! assistant panel (Wave 7).

use super::sidebar::NavItem;
use super::tab_fit::{self, MIN_TAB};
use super::tab_menu;
use super::tab_set::OpenTab;
use crate::theme::{self, Theme, icons};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Color32, Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use egui_phosphor::regular::{CARET_LEFT, CARET_RIGHT, PUSH_PIN};

/// The space between two tabs (`.tabs{gap:2px}`).
const GAP: f32 = 2.0;
/// A tab's height.
const TAB_HEIGHT: f32 = 28.0;
/// The hit area of a tab's close cross, a square (Wave 19 U28: `.tab .x{width:24px;height:24px}`;
/// it was 18).
pub(super) const CROSS_HIT: f32 = 24.0;
/// The chevrons and the All tabs button, with their gaps, when the strip overflows.
const CONTROLS: f32 = 24.0 + 24.0 + 52.0 + 3.0 * GAP;
/// The points a chevron scrolls by: about one and a half tabs at the minimum width.
const CHEVRON_STEP: f32 = 1.5 * MIN_TAB;
/// The left of a tab to the start of its label: padding, the 7-point mark and its gap.
const LABEL_LEFT: f32 = 25.0;
/// The right of an unpinned tab: the cross and its padding.
const CROSS_RIGHT: f32 = 26.0;
/// The right of a pinned tab: the pin and its padding (`.tab.pinned{padding-right:10px}`).
const PIN_RIGHT: f32 = 24.0;

/// What the tab bar reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabAction {
    /// A tab was clicked.
    Select(NavItem),
    /// A tab's cross, a middle click or Close in its menu.
    Close(NavItem),
    /// Close others, in a tab's menu.
    CloseOthers(NavItem),
    /// Close tabs to the right, in a tab's menu.
    CloseRight(NavItem),
    /// Close all, in a tab's menu or the All tabs list.
    CloseAll,
    /// Pin tab or Unpin tab.
    TogglePin(NavItem),
    /// A double click on a preview tab, or Keep tab open: it becomes a kept tab.
    Keep(NavItem),
    /// Reopen closed tab: the last one, or the named one (the empty sheet's buttons).
    Reopen(Option<NavItem>),
    /// A tab was dragged from one place to another.
    Move {
        /// Its place before.
        from: usize,
        /// Its place after.
        to: usize,
    },
    /// The search box was clicked.
    OpenPalette,
    /// The terminal icon was clicked.
    Dock,
    /// The assistant icon was clicked.
    Assistant,
    /// A link in the content opened a screen (the header's linked crumb), as its sidebar entry
    /// does.
    Go(NavItem),
}

/// What the strip remembers between frames: where it is scrolled, which tab it last scrolled
/// into view, a tab being dragged, and the All tabs filter.
#[derive(Debug, Clone, Default)]
pub(super) struct Strip {
    jump: Option<f32>,
    offset: f32,
    shown: Option<NavItem>,
    drag: Option<usize>,
    pub(super) filter: String,
}

/// What the bar draws.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bar<'a> {
    /// The open tabs, in order.
    pub(super) tabs: &'a [OpenTab],
    /// The selected tab.
    pub(super) active: Option<NavItem>,
    /// The active context's colour (the mock's `.ctxmark`).
    pub(super) mark: Option<Color32>,
    /// The active context's full name, for the tooltips.
    pub(super) context: Option<&'a str>,
    /// Whether a closed tab can be reopened.
    pub(super) can_reopen: bool,
    /// Whether the dock is shown (the terminal icon is drawn pressed).
    pub(super) dock_open: bool,
    /// Whether the assistant panel is shown.
    pub(super) assistant_open: bool,
}

/// Draws the bar.
pub(super) fn show(ui: &mut Ui, theme: &Theme, bar: &Bar<'_>, strip: &mut Strip) -> Vec<TabAction> {
    let p = &theme.palette;
    let mut actions = Vec::new();
    egui::Frame::new()
        .fill(p.sheet)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let size = Vec2::new(ui.available_width(), 30.0);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    right_tools(ui, theme, bar, &mut actions);
                    // The tabs take what the tools leave, so the search box and the tool buttons
                    // stay reachable with many tabs open.
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        tab_strip(ui, theme, bar, strip, &mut actions);
                    });
                },
            );
        });
    let rect = ui.min_rect();
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
    actions
}

/// Draws a short notice under the right end of the tab bar ("Pinned: unpin to close", UXR-T6)
/// for [`super::tab_ops::NOTICE_SECONDS`]; returns it while it is still due.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn notice(
    ui: &Ui,
    theme: &Theme,
    notice: Option<(&'static str, f64)>,
    now: f64,
) -> Option<(&'static str, f64)> {
    let (text, since) = notice?;
    let left = super::tab_ops::NOTICE_SECONDS - (now - since);
    if left <= 0.0 {
        return None;
    }
    let p = &theme.palette;
    let at = ui.min_rect().right_bottom() + Vec2::new(-12.0, 6.0);
    egui::Area::new(egui::Id::new("tab-notice"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.sheet)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(egui::CornerRadius::same(theme.radii.m))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(12.0).color(p.ink_2));
                });
        });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(left));
    Some((text, since))
}

/// The width a tab's label and its parts need.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn natural_width(ui: &Ui, tab: &OpenTab) -> (f32, bool) {
    let galley = ui.painter().layout_no_wrap(
        tab.item.title().to_owned(),
        theme::semibold_font(13.0),
        Color32::WHITE,
    );
    let right = if tab.pinned { PIN_RIGHT } else { CROSS_RIGHT };
    (LABEL_LEFT + galley.size().x + right, tab.pinned)
}

/// The tabs, the chevrons and the All tabs button when they overflow.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tab_strip(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    strip: &mut Strip,
    actions: &mut Vec<TabAction>,
) {
    ui.spacing_mut().item_spacing.x = GAP;
    let room = ui.available_width();
    let natural: Vec<(f32, bool)> = bar.tabs.iter().map(|t| natural_width(ui, t)).collect();
    let mut fit = tab_fit::fit(&natural, room, GAP);
    let overflow = fit.overflow;
    if overflow {
        fit = tab_fit::fit(&natural, room - CONTROLS, GAP);
        if chevron(ui, theme, CARET_LEFT, "Scroll tabs left").clicked() {
            strip.jump = Some((strip.offset - CHEVRON_STEP).max(0.0));
        }
    }
    let width = if overflow { room - CONTROLS } else { room };
    ui.allocate_ui(Vec2::new(width.max(0.0), 30.0), |ui| {
        ui.style_mut().always_scroll_the_only_direction = true;
        let mut area = egui::ScrollArea::horizontal()
            .id_salt("tab-strip")
            .auto_shrink([false, true])
            .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if let Some(x) = strip.jump.take() {
            area = area.horizontal_scroll_offset(x);
        }
        let out = area.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                tabs_row(ui, theme, bar, strip, &fit.widths, actions);
            });
        });
        strip.offset = out.state.offset.x;
    });
    if overflow {
        if chevron(ui, theme, CARET_RIGHT, "Scroll tabs right").clicked() {
            strip.jump = Some(strip.offset + CHEVRON_STEP);
        }
        tab_menu::all_tabs(ui, theme, bar, strip, actions);
    }
}

/// Every tab, then what a drag dropped.
fn tabs_row(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    strip: &mut Strip,
    widths: &[f32],
    actions: &mut Vec<TabAction>,
) {
    let mut rects = Vec::with_capacity(bar.tabs.len());
    let mut dropped = None;
    for (index, (tab, width)) in bar.tabs.iter().zip(widths).enumerate() {
        let selected = bar.active == Some(tab.item);
        let drawn = tab_button(ui, theme, bar, tab, *width, selected);
        if selected && strip.shown != bar.active {
            ui.scroll_to_rect(drawn.rect, None);
            strip.shown = bar.active;
        }
        if drawn.response.drag_started() {
            strip.drag = Some(index);
        }
        if drawn.response.drag_stopped()
            && let Some(from) = strip.drag.take()
        {
            dropped = ui.ctx().pointer_latest_pos().map(|at| (from, at.x));
        }
        actions.extend(drawn.action);
        rects.push(drawn.rect);
    }
    if bar.active.is_none() {
        strip.shown = None;
    }
    if let Some(from) = strip.drag {
        drag_marker(ui, theme, &rects, from);
    }
    if let Some((from, x)) = dropped {
        let to = drop_index(&rects, x, from);
        if to != from {
            actions.push(TabAction::Move { from, to });
        }
    }
}

/// Where a tab dragged from `from` and dropped at `x` goes: before the first tab whose middle is
/// right of `x`, counted without the dragged tab.
fn drop_index(rects: &[Rect], x: f32, from: usize) -> usize {
    let before = rects.iter().filter(|r| r.center().x < x).count();
    if before > from {
        before.saturating_sub(1)
    } else {
        before
    }
}

/// The accent line where a dragged tab would land.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn drag_marker(ui: &Ui, theme: &Theme, rects: &[Rect], from: usize) {
    let Some(at) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let Some(first) = rects.first() else {
        return;
    };
    if rects.get(from).is_some_and(|r| r.contains(at)) {
        return;
    }
    let edge = rects
        .iter()
        .filter(|r| r.center().x < at.x)
        .map(|r| r.right() + GAP / 2.0)
        .next_back()
        .unwrap_or(first.left() - GAP / 2.0);
    ui.painter().vline(
        edge,
        first.y_range(),
        Stroke::new(2.0, theme.palette.accent),
    );
}

/// A chevron beside an overflowing strip (`.tab-nav`).
fn chevron(ui: &mut Ui, theme: &Theme, glyph: &str, label: &str) -> egui::Response {
    let p = &theme.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(24.0, 26.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(theme.radii.s), p.sheet_2);
    }
    let ink = if response.hovered() { p.ink } else { p.ink_3 };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(13.0),
        ink,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.on_hover_text(label)
}

/// The assistant and terminal icons and the search box, drawn right to left: the assistant first,
/// so the terminal sits at its left (the mock's order).
fn right_tools(ui: &mut Ui, theme: &Theme, bar: &Bar<'_>, actions: &mut Vec<TabAction>) {
    let p = &theme.palette;
    ui.spacing_mut().item_spacing.x = 4.0;
    let assistant = tool(
        ui,
        theme,
        icons::SPARKLE,
        "Assistant (Ctrl+I)",
        "Assistant",
        bar.assistant_open,
    );
    if assistant.clicked() {
        actions.push(TabAction::Assistant);
    }
    let terminal = tool(
        ui,
        theme,
        icons::TERMINAL_WINDOW,
        "Terminal (Ctrl+J)",
        "Terminal",
        bar.dock_open,
    );
    if terminal.clicked() {
        actions.push(TabAction::Dock);
    }
    let (rect, search) = ui.allocate_exact_size(Vec2::new(290.0, 28.0), egui::Sense::click());
    let fill = if search.hovered() { p.sheet_2 } else { p.sheet };
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(theme.radii.m),
        fill,
        Stroke::new(1.0, p.line),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.left_center() + Vec2::new(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("{}  Search pods, kinds, commands", icons::MAGNIFYING_GLASS),
        egui::FontId::proportional(13.0),
        p.ink_3,
    );
    search.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            "Search pods, kinds, commands",
        )
    });
    crate::keymap::view::paint_kbd_trailing(ui, p, rect, "Ctrl K");
    if search.clicked() {
        actions.push(TabAction::OpenPalette);
    }
}

/// A tool icon on the right of the bar (the terminal's `data-act="dock"` and the assistant's):
/// pressed buttons, `aria-pressed` in the mock, get the selected tab's fill.
fn tool(
    ui: &mut Ui,
    theme: &Theme,
    glyph: &str,
    tip: &str,
    label: &str,
    pressed: bool,
) -> egui::Response {
    let p = &theme.palette;
    let ink = if pressed { p.ink } else { p.ink_3 };
    let fill = if pressed {
        p.sheet_2
    } else {
        Color32::TRANSPARENT
    };
    let response = ui
        .add(
            egui::Button::new(RichText::new(glyph).size(16.0).color(ink))
                .fill(fill)
                .frame(pressed)
                .min_size(Vec2::splat(30.0)),
        )
        .on_hover_text(tip);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, pressed, label));
    response
}

/// A drawn tab: where it is, its response (for drags) and what it asked for.
struct Drawn {
    rect: Rect,
    response: egui::Response,
    action: Option<TabAction>,
}

/// The label, cut with an ellipsis to `width`, italic for a preview tab (T5).
fn label_galley(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    ink: Color32,
    italics: bool,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font,
            color: ink,
            italics,
            ..TextFormat::default()
        },
    );
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// Paints a tab's fill, mark and label.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_tab(ui: &Ui, theme: &Theme, bar: &Bar<'_>, tab: &OpenTab, rect: Rect, look: (bool, bool)) {
    let (selected, hovered) = look;
    let p = &theme.palette;
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 7, p.sheet_2);
        painter.rect_stroke(rect, 7, Stroke::new(1.0, p.line), StrokeKind::Inside);
    } else if hovered {
        painter.rect_filled(rect, 7, p.sheet_2);
    }
    if let Some(color) = bar.mark {
        let m = Rect::from_center_size(
            Pos2::new(rect.left() + 13.5, rect.center().y),
            Vec2::splat(7.0),
        );
        painter.rect_filled(m, 2, color);
    }
    let ink = if selected { p.ink } else { p.ink_3 };
    let font = if selected {
        theme::semibold_font(13.0)
    } else {
        egui::FontId::proportional(13.0)
    };
    let right = if tab.pinned { PIN_RIGHT } else { CROSS_RIGHT };
    let room = rect.width() - LABEL_LEFT - right;
    let galley = label_galley(ui, tab.item.title(), font, ink, tab.preview, room);
    let at = Pos2::new(
        rect.left() + LABEL_LEFT,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(at, galley, ink);
    if tab.pinned {
        painter.text(
            Pos2::new(rect.right() - 15.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            PUSH_PIN,
            egui::FontId::proportional(12.0),
            p.ink_3,
        );
    }
}

/// One tab: fill, mark, label, then the cross (or the pin) over the fill.
fn tab_button(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    tab: &OpenTab,
    width: f32,
    selected: bool,
) -> Drawn {
    let title = tab.item.title();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, true, selected, format!("{title} tab"))
    });
    let hovered = response.hovered();
    if ui.is_rect_visible(rect) {
        paint_tab(ui, theme, bar, tab, rect, (selected, hovered));
    }
    let mut action = None;
    if !tab.pinned && cross(ui, theme, rect, &response, title, selected || hovered).clicked() {
        action = Some(TabAction::Close(tab.item));
    }
    let response = response.on_hover_text(tooltip(tab, bar.context));
    if action.is_none() {
        action = tab_click(&response, tab);
    }
    response.context_menu(|ui| {
        if let Some(chosen) = tab_menu::tab_menu(ui, bar, tab) {
            action = Some(chosen);
            ui.close();
        }
    });
    Drawn {
        rect,
        response,
        action,
    }
}

/// What a click on a tab asks for: middle click closes (T1), a double click keeps a preview tab
/// (T5), a click selects.
fn tab_click(response: &egui::Response, tab: &OpenTab) -> Option<TabAction> {
    if response.clicked_by(PointerButton::Middle) && !tab.pinned {
        Some(TabAction::Close(tab.item))
    } else if response.double_clicked() && tab.preview {
        Some(TabAction::Keep(tab.item))
    } else if response.clicked() {
        Some(TabAction::Select(tab.item))
    } else {
        None
    }
}

/// The cross of an unpinned tab: always drawn, faint at rest (`.tab .x{opacity:.55}`), full ink
/// when the tab is hovered or selected, with a fill under the pointer.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn cross(
    ui: &Ui,
    theme: &Theme,
    rect: Rect,
    tab: &egui::Response,
    title: &str,
    strong: bool,
) -> egui::Response {
    let p = &theme.palette;
    let at = Rect::from_center_size(
        Pos2::new(rect.right() - 15.0, rect.center().y),
        Vec2::splat(CROSS_HIT),
    );
    let close = ui.interact(at, tab.id.with("close"), Sense::click());
    close.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Close tab {title}"))
    });
    let hot = close.hovered();
    if hot {
        ui.painter().rect_filled(at, 4, p.sheet_3);
    }
    let ink = if hot {
        p.ink
    } else if strong {
        p.ink_2
    } else {
        p.ink_3.gamma_multiply(0.55)
    };
    ui.painter().text(
        at.center(),
        egui::Align2::CENTER_CENTER,
        icons::X,
        egui::FontId::proportional(12.0),
        ink,
    );
    close.on_hover_text("Close tab (Ctrl+W, middle click)")
}

/// A tab's tooltip: the full label, the preview note, and the context's full name (T8).
fn tooltip(tab: &OpenTab, context: Option<&str>) -> String {
    let mut text = tab.item.title().to_owned();
    if tab.preview {
        text.push_str(" (preview: replaced by the next screen you open; double-click to keep)");
    }
    if let Some(full) = context {
        text.push('\n');
        text.push_str(full);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: tabs whose middles are at 50, 150 and 250. Dragging the first (0) to x = 200 passes
    // two middles; without itself that is place 1. Dragging the last (2) to x = 10 passes none:
    // place 0.
    #[test]
    fn a_drop_lands_between_the_tabs_it_passed() {
        let r = |x: f32| Rect::from_min_size(Pos2::new(x, 0.0), Vec2::new(100.0, 28.0));
        let rects = [r(0.0), r(100.0), r(200.0)];
        assert_eq!(drop_index(&rects, 200.0, 0), 1);
        assert_eq!(drop_index(&rects, 10.0, 2), 0);
        assert_eq!(drop_index(&rects, 120.0, 1), 1);
    }

    // derived from UXR-T8: the tooltip has the full label and the context's full name.
    #[test]
    fn the_tooltip_names_the_screen_and_the_full_context() {
        let tab = OpenTab {
            item: NavItem::Pods,
            pinned: false,
            preview: false,
        };
        assert_eq!(
            tooltip(
                &tab,
                Some("arn:aws:eks:eu-west-1:111122223333:cluster/payments")
            ),
            "Pods\narn:aws:eks:eu-west-1:111122223333:cluster/payments"
        );
    }
}
