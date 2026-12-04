//! The tab menu (UXR-T4, the mock's `S.tabmenu==="ctx"`) and the All tabs list (UXR-T2,
//! `S.tabmenu==="list"`). Both report [`TabAction`]s; the shell applies them.

use super::tab_set::OpenTab;
use super::tabs::{Bar, GroupBar, Routed, Strip, TabAction};
use crate::theme::Theme;
use egui::{Button, Color32, CornerRadius, RichText, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use egui_phosphor::regular::{
    ARROW_COUNTER_CLOCKWISE, ARROW_LINE_RIGHT, CHECK, LIST, PUSH_PIN, STACK, X, X_SQUARE,
};

/// One menu row: an icon, the words, and the keys on the right.
fn item(ui: &mut Ui, icon: &str, words: &str, keys: &str, enabled: bool) -> bool {
    let mut button = Button::new(format!("{icon}  {words}")).min_size(Vec2::new(230.0, 0.0));
    if !keys.is_empty() {
        button = button.shortcut_text(keys);
    }
    ui.add_enabled(enabled, button).clicked()
}

/// What each bulk close would close, counted over the unpinned tabs.
struct Counts {
    others: usize,
    right: usize,
    all: usize,
}

fn counts(tabs: &[OpenTab], tab: &OpenTab) -> Counts {
    let at = tabs.iter().position(|t| t.item == tab.item).unwrap_or(0);
    Counts {
        others: tabs
            .iter()
            .filter(|t| t.item != tab.item && !t.pinned)
            .count(),
        right: tabs
            .iter()
            .skip(at.saturating_add(1))
            .filter(|t| !t.pinned)
            .count(),
        all: tabs.iter().filter(|t| !t.pinned).count(),
    }
}

/// The right-click menu of `tab`: Close, Close others, Close tabs to the right, Close all, Pin or
/// Unpin, Keep tab open (preview tabs), Reopen closed tab. A choice that would do nothing is drawn
/// disabled. Copy name is for object tabs, and this app's tabs are screens, so it is not offered.
pub(super) fn tab_menu(ui: &mut Ui, group: &GroupBar<'_>, tab: &OpenTab) -> Option<TabAction> {
    let c = counts(group.tabs, tab);
    let item_of = tab.item;
    let mut chosen = None;
    if item(ui, X, "Close", "Ctrl W", !tab.pinned) {
        chosen = Some(TabAction::Close(item_of));
    }
    if item(ui, X_SQUARE, "Close others", "", c.others > 0) {
        chosen = Some(TabAction::CloseOthers(item_of));
    }
    if item(
        ui,
        ARROW_LINE_RIGHT,
        "Close tabs to the right",
        "",
        c.right > 0,
    ) {
        chosen = Some(TabAction::CloseRight(item_of));
    }
    if item(ui, STACK, "Close all", "", c.all > 0) {
        chosen = Some(TabAction::CloseAll);
    }
    ui.separator();
    let pin = if tab.pinned { "Unpin tab" } else { "Pin tab" };
    if item(ui, PUSH_PIN, pin, "", true) {
        chosen = Some(TabAction::TogglePin(item_of));
    }
    if tab.preview && item(ui, CHECK, "Keep tab open (double-click)", "", true) {
        chosen = Some(TabAction::Keep(item_of));
    }
    let reopen = "Reopen closed tab";
    if item(
        ui,
        ARROW_COUNTER_CLOCKWISE,
        reopen,
        "Ctrl Shift T",
        group.can_reopen,
    ) {
        chosen = Some(TabAction::Reopen(None));
    }
    ui.separator();
    ui.label(
        RichText::new("Pinned tabs stay on Close others and Close all")
            .size(12.0)
            .weak(),
    );
    chosen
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
                    let title = tab.item.title();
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
    let title = tab.item.title();
    let on = match (&group.label, group.active) {
        (Some(label), false) => format!(" on {}", label.name),
        (Some(_) | None, _) => String::new(),
    };
    let size = Vec2::new(ui.available_width(), 26.0);
    let (rect, row) = ui.allocate_exact_size(size, Sense::click());
    row.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{title}{on}")));
    let selected = group.selected == Some(tab.item);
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
    let mut text = RichText::new(title).size(13.0).color(p.ink);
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
            return Some(Routed::of(group, TabAction::Close(tab.item)));
        }
    }
    row.clicked()
        .then(|| Routed::of(group, TabAction::Select(tab.item)))
}
