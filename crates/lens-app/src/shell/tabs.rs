//! The tab bar (the mock's `renderTabs`): one tab per open screen, each marked with the active
//! context's colour, a close button, and the search and tool buttons on the right.
//!
//! The terminal icon shows and hides the dock (task W). The assistant icon shows and hides the
//! assistant panel (Wave 7; it was drawn disabled before).

use super::sidebar::NavItem;
use crate::theme::{self, Theme, icons};
use egui::{
    Color32, Margin, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};

/// What the tab bar reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabAction {
    /// A tab was clicked.
    Select(NavItem),
    /// A tab's close button was clicked.
    Close(NavItem),
    /// The search box was clicked.
    OpenPalette,
    /// The terminal icon was clicked.
    Dock,
    /// The assistant icon was clicked.
    Assistant,
}

/// Draws the bar. `mark` is the active context's colour (the mock's `.ctxmark`).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    tabs: &[NavItem],
    current: NavItem,
    mark: Option<Color32>,
    dock_open: bool,
    assistant_open: bool,
) -> Vec<TabAction> {
    let p = &theme.palette;
    let mut actions = Vec::new();
    egui::Frame::new()
        .fill(p.sheet)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let bar = Vec2::new(ui.available_width(), 30.0);
            ui.allocate_ui_with_layout(
                bar,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // The row runs right to left: the assistant is drawn first, so the terminal
                        // sits at its left (the mock's order).
                        if tool(
                            ui,
                            theme,
                            icons::SPARKLE,
                            "Assistant (Ctrl+I)",
                            "Assistant",
                            assistant_open,
                        )
                        .clicked()
                        {
                            actions.push(TabAction::Assistant);
                        }
                        if tool(
                            ui,
                            theme,
                            icons::TERMINAL_WINDOW,
                            "Terminal (Ctrl+J)",
                            "Terminal",
                            dock_open,
                        )
                        .clicked()
                        {
                            actions.push(TabAction::Dock);
                        }
                        let (rect, search) =
                            ui.allocate_exact_size(Vec2::new(290.0, 28.0), egui::Sense::click());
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
                    // The tabs take what the tools leave and scroll sideways past it, so the search
                    // box and the tool buttons stay reachable with many tabs open.
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("tab-strip")
                            .auto_shrink([false, true])
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for tab in tabs {
                                        if let Some(action) = tab_button(
                                            ui,
                                            theme,
                                            *tab,
                                            *tab == current,
                                            mark,
                                            tabs.len() > 1,
                                        ) {
                                            actions.push(action);
                                        }
                                    }
                                });
                            });
                    });
                },
            );
        });
    let rect = ui.min_rect();
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
    actions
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

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tab_button(
    ui: &mut Ui,
    theme: &Theme,
    tab: NavItem,
    selected: bool,
    mark: Option<Color32>,
    closable: bool,
) -> Option<TabAction> {
    let p = &theme.palette;
    let title = tab.title();
    let font = if selected {
        theme::semibold_font(13.0)
    } else {
        egui::FontId::proportional(13.0)
    };
    let ink = if selected { p.ink } else { p.ink_3 };
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, ink);
    let close_w = if closable { 26.0 } else { 8.0 };
    let size = Vec2::new(10.0 + 7.0 + 8.0 + galley.size().x + close_w, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, true, selected, format!("{title} tab"))
    });
    let close_rect = egui::Rect::from_center_size(
        egui::Pos2::new(rect.right() - 17.0, rect.center().y),
        Vec2::splat(18.0),
    );
    let mut action = None;
    let mut close_hovered = false;
    if closable && (selected || response.hovered()) {
        let close = ui.interact(close_rect, response.id.with("close"), Sense::click());
        close.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("Close tab {title}"))
        });
        close_hovered = close.hovered();
        if close.clicked() {
            action = Some(TabAction::Close(tab));
        }
        if close_hovered {
            ui.painter().rect_filled(close_rect, 4, p.sheet_3);
        }
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            icons::X,
            egui::FontId::proportional(12.0),
            if close_hovered { p.ink } else { p.ink_3 },
        );
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 7, p.sheet_2);
            painter.rect_stroke(rect, 7, Stroke::new(1.0, p.line), StrokeKind::Inside);
        } else if response.hovered() {
            painter.rect_filled(rect, 7, p.sheet_2);
        }
        if let Some(color) = mark {
            let m = egui::Rect::from_center_size(
                egui::Pos2::new(rect.left() + 13.5, rect.center().y),
                Vec2::splat(7.0),
            );
            painter.rect_filled(m, 2, color);
        }
        painter.galley(
            egui::Pos2::new(rect.left() + 25.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
    }
    if action.is_none() && response.clicked() && !close_hovered {
        action = Some(TabAction::Select(tab));
    }
    action
}
