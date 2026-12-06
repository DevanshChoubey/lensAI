//! The tab menu (UXR-T4, the mock's `S.tabmenu==="ctx"`) and the All tabs list (UXR-T2,
//! `S.tabmenu==="list"`). Both report [`TabAction`]s; the shell applies them.

use super::tab_set::OpenTab;
use super::tabs::{Bar, GroupBar, Routed, Strip, TabAction};
use crate::menu::{self, Line};
use crate::theme::Theme;
use egui::{Button, Color32, CornerRadius, RichText, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use egui_phosphor::regular::{
    ARROW_COUNTER_CLOCKWISE, ARROW_LINE_RIGHT, LIST, PUSH_PIN, PUSH_PIN_SIMPLE, STACK, X, X_SQUARE,
};

/// What each bulk close would close, counted over the unpinned tabs.
struct Counts {
    others: usize,
    right: usize,
    all: usize,
}

fn counts(tabs: &[OpenTab], tab: &OpenTab) -> Counts {
    let at = tabs.iter().position(|t| t.id == tab.id).unwrap_or(0);
    Counts {
        others: tabs.iter().filter(|t| t.id != tab.id && !t.pinned).count(),
        right: tabs
            .iter()
            .skip(at.saturating_add(1))
            .filter(|t| !t.pinned)
            .count(),
        all: tabs.iter().filter(|t| !t.pinned).count(),
    }
}

/// The right-click menu of `tab` (Y6): Keep (preview tabs), Pin or Unpin, then the closes. A choice
/// that would do nothing is left out.
pub(super) fn tab_menu(
    response: &egui::Response,
    group: &GroupBar<'_>,
    tab: &OpenTab,
) -> Option<TabAction> {
    let name = group.label.as_ref().map(|l| l.name.as_str());
    let on = name.map_or_else(String::new, |name| format!(" on {name}"));
    menu::show(response, &format!("{}{on}", tab.label()), || {
        let c = counts(group.tabs, tab);
        let mut lines = Vec::new();
        if tab.preview {
            lines.push(Line::item(
                PUSH_PIN_SIMPLE,
                "Keep tab",
                TabAction::Keep(tab.id),
            ));
        }
        let pin = if tab.pinned { "Unpin tab" } else { "Pin tab" };
        lines.push(Line::item(PUSH_PIN, pin, TabAction::TogglePin(tab.id)));
        let mut closes = Vec::new();
        if !tab.pinned {
            let close = TabAction::Close(tab.id);
            closes.push(Line::keyed(X, "Close tab", "Ctrl+W", close));
        }
        if c.others > 0 {
            let close = TabAction::CloseOthers(tab.id);
            closes.push(Line::item(X_SQUARE, "Close other tabs", close));
        }
        if c.right > 0 {
            let close = TabAction::CloseRight(tab.id);
            closes.push(Line::item(
                ARROW_LINE_RIGHT,
                "Close tabs to the right",
                close,
            ));
        }
        if c.all > 0 {
            let words = name.map_or_else(
                || "Close all tabs".to_owned(),
                |name| {
                    let name = kubecortex_core::middle_ellipsis(name, 22);
                    format!("Close all {name} tabs")
                },
            );
            closes.push(Line::item(STACK, words, TabAction::CloseAll));
        }
        if !closes.is_empty() {
            lines.push(Line::Separator);
            lines.extend(closes);
        }
        if group.can_reopen {
            lines.push(Line::Separator);
            lines.push(Line::keyed(
                ARROW_COUNTER_CLOCKWISE,
                "Reopen closed tab",
                "Ctrl+Shift+T",
                TabAction::Reopen(None),
            ));
        }
        lines
    })
}

/// The "All tabs (N)" button and its list: a filter, a row per tab (each group under its
/// context's name) with its cross, Close all and Reopen closed.
pub(super) fn all_tabs(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    strip: &mut Strip,
    actions: &mut Vec<Routed>,
) {
    let p = &theme.palette;
    let count = bar.tab_count();
    let button = ui
        .add(
            Button::new(
                RichText::new(format!("{LIST} {count}"))
                    .size(12.0)
                    .color(p.ink_2),
            )
            .stroke(egui::Stroke::new(1.0, p.line))
            .fill(Color32::TRANSPARENT)
            .min_size(Vec2::new(52.0, 26.0)),
        )
        .on_hover_text("All tabs");
    button.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("All tabs, {count} open"))
    });
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(300.0);
            let hint = format!("Filter {count} tabs");
            ui.add(egui::TextEdit::singleline(&mut strip.filter).hint_text(hint));
            let wanted = strip.filter.to_lowercase();
            let mut shown = 0_usize;
            for group in &bar.groups {
                let mut named = false;
                for tab in group.tabs {
                    let title = tab.label();
                    if !title.to_lowercase().contains(&wanted) {
                        continue;
                    }
                    if !named && let Some(label) = &group.label {
                        named = true;
                        ui.label(RichText::new(&label.name).size(11.5).color(p.ink_3));
                    }
                    shown = shown.saturating_add(1);
                    actions.extend(list_row(ui, theme, group, tab));
                }
            }
            if shown == 0 {
                ui.label(RichText::new("No tab matches.").color(p.ink_3));
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Close all").clicked() {
                    actions.push(Routed::bare(TabAction::CloseAll));
                }
                let reopen = ui.add_enabled(bar.can_reopen(), Button::new("Reopen closed"));
                if reopen.clicked() {
                    actions.push(Routed::bare(TabAction::Reopen(None)));
                }
                ui.label(
                    RichText::new(format!("{count} open"))
                        .size(12.0)
                        .color(p.ink_3),
                );
            });
        });
}

/// A row of the All tabs list: the mark, the label (italic for a preview tab) and a cross, or a
/// pin for a pinned tab.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn list_row(ui: &mut Ui, theme: &Theme, group: &GroupBar<'_>, tab: &OpenTab) -> Option<Routed> {
    let p = &theme.palette;
    let title = tab.label();
    let on = match (&group.label, group.active) {
        (Some(label), false) => format!(" on {}", label.name),
        (Some(_) | None, _) => String::new(),
    };
    let size = Vec2::new(ui.available_width(), 26.0);
    let (rect, row) = ui.allocate_exact_size(size, Sense::click());
    row.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{title}{on}")));
    let selected = group.selected == Some(tab.id);
    if selected || row.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.radii.s), p.sheet_2);
    }
    if let Some(color) = group.label.as_ref().map(|l| l.color) {
        let m = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            Vec2::splat(7.0),
        );
        ui.painter().rect_filled(m, 2, color);
    }
    let mut text = RichText::new(&title).size(13.0).color(p.ink);
    if tab.preview {
        text = text.italics();
    }
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        rect.width() - 54.0,
        egui::TextStyle::Body,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.ink,
    );
    let at = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 14.0, rect.center().y),
        Vec2::splat(20.0),
    );
    if tab.pinned {
        ui.painter().text(
            at.center(),
            egui::Align2::CENTER_CENTER,
            PUSH_PIN,
            egui::FontId::proportional(12.0),
            p.ink_3,
        );
    } else {
        let close = ui.interact(at, row.id.with("close"), Sense::click());
        close.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("Close {title}{on}"))
        });
        if close.hovered() {
            ui.painter().rect_filled(at, 4, p.sheet_3);
        }
        ui.painter().text(
            at.center(),
            egui::Align2::CENTER_CENTER,
            X,
            egui::FontId::proportional(11.0),
            if close.hovered() { p.ink } else { p.ink_3 },
        );
        if close.clicked() {
            return Some(Routed::of(group, TabAction::Close(tab.id)));
        }
    }
    row.clicked()
        .then(|| Routed::of(group, TabAction::Select(tab.id)))
}
