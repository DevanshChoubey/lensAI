//! The panel around the thread: the header, the list of conversations, the contract and the
//! "no model" state (`.drawer-h`, the conversations list, `.contract` and `.drawer-empty`).

use super::rich::{muted, primary};
use super::state::AssistantState;
use super::{Ctx, PanelEvent};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{
    Button, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, vec2,
};
use kubecortex_core::{AssistantStatus, SetupStep};

/// The height of one row of the conversation list (title and its line).
const LIST_ROW: f32 = 40.0;
/// The most the list grows before it scrolls (`max-height:168px`).
const LIST_MAX: f32 = 168.0;

/// `.drawer-h`: the icon, "Assistant", the badge, and the close button.
pub(super) fn header(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    status: &AssistantStatus,
    state: &mut AssistantState,
    events: &mut Vec<PanelEvent>,
) {
    let theme = cx.theme;
    let p = &theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(theme::icons::SPARKLE)
                .size(18.0)
                .color(p.accent),
        );
        ui.label(
            RichText::new("Assistant")
                .font(theme::semibold_font(16.0))
                .color(p.ink),
        );
        match status {
            AssistantStatus::NotConfigured { .. } => badge(ui, theme, "not set up", None),
            AssistantStatus::Ready {
                provider, model, ..
            } => {
                let place = if provider.local {
                    "on this machine"
                } else {
                    "cloud"
                };
                badge(
                    ui,
                    theme,
                    &format!("{place}, {model}"),
                    Some(&format!(
                        "Questions and what the assistant reads go to {}",
                        provider.host
                    )),
                );
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(Button::new(RichText::new(theme::icons::X).size(16.0)).frame(false))
                .on_hover_text("Close (Ctrl+I)")
                .clicked()
            {
                events.push(PanelEvent::Close);
            }
            conversation_menu(ui, cx, state);
            // Expand to the most the panel may take, or back to the width it was set to.
            let ctx = ui.ctx().clone();
            let wide = crate::screens::panel_size::is_expanded(&ctx, super::PANEL_KEY);
            let (glyph, name, hint) = if wide {
                (
                    egui_phosphor::regular::ARROWS_IN_SIMPLE,
                    "Collapse",
                    "Back to the set width",
                )
            } else {
                (
                    egui_phosphor::regular::ARROWS_OUT_SIMPLE,
                    "Expand",
                    "Expand to 80% of the window",
                )
            };
            let button = ui.add(Button::new(RichText::new(glyph).size(15.0)).frame(false));
            button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
            if button.on_hover_text(hint).clicked() {
                crate::screens::panel_size::set_expanded(&ctx, super::PANEL_KEY, !wide);
            }
        });
    });
}

fn badge(ui: &mut Ui, theme: &Theme, text: &str, hover: Option<&str>) {
    let p = &theme.palette;
    let response = Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(p.ink_2));
        })
        .response;
    if let Some(hover) = hover {
        response.on_hover_text(hover);
    }
}

/// The words on the Conversations button's name and tooltip (`convb19`).
const CONVERSATIONS_HINT: &str = "Conversations, kept in memory until you quit";

/// The header's Conversations button and its menu (U6): the count, a caret, and under it the list,
/// selected by a click; long lists are laid out by row (rule D10). With no conversation there is
/// no button: the empty state says so.
fn conversation_menu(ui: &mut Ui, cx: &Ctx<'_>, state: &mut AssistantState) {
    let count = state.conversations.len();
    if count == 0 {
        return;
    }
    let p = &cx.theme.palette;
    let text = format!(
        "{}  {count}  {}",
        egui_phosphor::regular::CHATS,
        egui_phosphor::regular::CARET_DOWN
    );
    let button = ui.add(
        Button::new(RichText::new(text).size(12.0).color(p.ink_2))
            .stroke(Stroke::new(1.0, p.line))
            .fill(p.sheet),
    );
    let name = format!("Conversations, {count}");
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    let button = button.on_hover_text(CONVERSATIONS_HINT);
    let mut chosen = None;
    egui::Popup::menu(&button).width(330.0).show(|ui| {
        ui.set_min_width(310.0);
        ScrollArea::vertical()
            .id_salt("assistant-conversations")
            .max_height(LIST_MAX)
            .auto_shrink([false, true])
            .show_rows(ui, LIST_ROW, count, |ui, rows| {
                for index in rows {
                    let Some(c) = state.conversations.get(index) else {
                        continue;
                    };
                    let selected = state.selected == Some(index);
                    let meta =
                        format!("{}, {}", format_hms(c.started, cx.zone), c.context.as_str());
                    if list_row(ui, cx.theme, &c.title, &meta, selected) {
                        chosen = Some(index);
                    }
                }
            });
        ui.add_space(4.0);
        muted(ui, cx.theme, "Kept in memory until you quit.");
    });
    if let Some(index) = chosen {
        state.selected = Some(index);
        egui::Popup::close_all(ui.ctx());
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn list_row(ui: &mut Ui, theme: &Theme, title: &str, meta: &str, selected: bool) -> bool {
    let p = &theme.palette;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, LIST_ROW), Sense::click());
    if selected {
        // A neutral fill and a 3 px accent bar, not an accent fill (U4).
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.radii.m), p.sheet_3);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
            CornerRadius::same(2),
            p.accent,
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.radii.m), p.sheet_2);
    }
    let font = if selected {
        theme::semibold_font(13.0)
    } else {
        egui::FontId::proportional(13.0)
    };
    let inner = rect.shrink2(vec2(8.0, 4.0));
    let title_galley = ui
        .painter()
        .layout(title.to_owned(), font, p.ink, inner.width());
    let first = title_galley.rows.first().map_or(13.0, |r| r.height());
    ui.painter().galley(inner.min, title_galley, p.ink);
    ui.painter().text(
        egui::pos2(inner.min.x, inner.min.y + first + 3.0),
        egui::Align2::LEFT_TOP,
        meta,
        egui::FontId::proportional(12.0),
        p.ink_3,
    );
    response.clicked()
}

/// The whole contract, in the words the mock's `.contract` has.
pub(super) const CONTRACT: &str = "The assistant reads what this app can read and cites each source with how \
     fresh it was. It never changes the cluster: a change it suggests is a \
     proposal, and you confirm it in the same dialog as your own clicks. Secret \
     values, Helm values, terminal contents and Secret YAML are never sent to \
     it. Nothing goes to the model until you press Send or Ask why.";

/// The contract as one line, "Reads only · proposes, you confirm · sends to api.example.com".
pub(super) fn contract_line(host: &str) -> String {
    if host.is_empty() {
        "Reads only · proposes, you confirm".to_owned()
    } else {
        format!("Reads only · proposes, you confirm · sends to {host}")
    }
}

/// `.contract`: what the assistant is and where a question goes. Shown whole when `full` (the
/// empty and no-model states and the first question of a session), else as one line with the whole
/// text behind its info button (U6).
pub(super) fn contract(ui: &mut Ui, theme: &Theme, host: &str, full: bool) {
    let p = &theme.palette;
    if full {
        Frame::new()
            .fill(p.sheet_2)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(theme.radii.l))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(CONTRACT).size(12.0).color(p.ink_2));
            });
        ui.add_space(14.0);
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(
            egui::Label::new(RichText::new(contract_line(host)).size(12.0).color(p.ink_2))
                .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let info = ui.add(
                Button::new(
                    RichText::new(egui_phosphor::regular::INFO)
                        .size(14.0)
                        .color(p.ink_3),
                )
                .frame(false)
                .min_size(vec2(24.0, 24.0)),
            );
            info.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, "What the assistant may do")
            });
            let info = info.on_hover_text(CONTRACT);
            egui::Popup::menu(&info).width(320.0).show(|ui| {
                ui.set_max_width(300.0);
                ui.label(RichText::new(CONTRACT).size(12.0).color(p.ink_2));
            });
        });
    });
    let rect = ui.available_rect_before_wrap();
    ui.painter()
        .hline(rect.x_range(), rect.min.y, Stroke::new(1.0, p.line));
    ui.add_space(12.0);
}

/// `.drawer-empty`: no model is set up, and what is still needed.
pub(super) fn setup(
    ui: &mut Ui,
    theme: &Theme,
    missing: &[SetupStep],
    events: &mut Vec<PanelEvent>,
) {
    let p = &theme.palette;
    ui.vertical_centered(|ui| {
        ui.add_space(26.0);
        ui.label(
            RichText::new(theme::icons::SPARKLE)
                .size(14.0)
                .color(p.ink_3),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new("No model is set up")
                .font(theme::semibold_font(15.0))
                .color(p.ink),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "The assistant needs a model to answer. Choose a model running on this machine, \
                 or add your own API key, in Settings. Until then nothing is sent anywhere.",
            )
            .color(p.ink_2),
        );
        if !missing.is_empty() {
            let words: Vec<&str> = missing.iter().map(|m| m.label()).collect();
            ui.add_space(6.0);
            muted(ui, theme, &format!("Still needed: {}.", words.join(", ")));
        }
        ui.add_space(12.0);
        if primary(ui, theme, "Set up a model", true).clicked() {
            events.push(PanelEvent::OpenSettings);
        }
    });
}
