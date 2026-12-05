//! The context switcher (UXR-C3 in `docs/plans/ux-recheck.md`, the mock's `ctxsw` menu): clicking
//! the sidebar's context card, or pressing `C`, opens a popover with a search field and one row per
//! context. Enter switches to the first row that matches, Esc closes.
//!
//! The switcher only reports a pick; the app opens the context (rule D4). Names are cut by
//! `kubecortex_core::middle_ellipsis` with the full name on hover (rule C5).

use super::ContextView;
use super::status::RailHealth;
use crate::theme::{self, Theme, icons};
use egui::{
    Align, FontId, Id, Key, Layout, Margin, Popup, PopupCloseBehavior, Response, RichText, Sense,
    Stroke, TextEdit, Ui, Vec2, WidgetInfo, WidgetType,
};
use kubecortex_core::{ContextId, middle_ellipsis};

/// The popup's id: the card toggles it and the `C` key opens it.
const POPUP_ID: &str = "context-switcher";

/// What a row keeps of the display name (`mid(c.name, 34)` in the mock).
const NAME_CHARS: usize = 34;

/// What a row keeps of the kubeconfig name (`mid(c.full, 46)` in the mock).
const FULL_CHARS: usize = 46;

/// What the user picked in the switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SwitcherPick {
    /// Switch to this context.
    Context(ContextId),
    /// The "Manage connections" button at the foot.
    Manage,
}

/// Opens the switcher with an empty search, as the card does (the `C` key).
pub(crate) fn open_switcher(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<String>(query_id()));
    Popup::open_id(ctx, Id::new(POPUP_ID));
}

fn query_id() -> Id {
    Id::new(POPUP_ID).with("query")
}

/// Whether `context` matches the search: its name, where it runs and its full name, ignoring case.
fn matches(context: &ContextView, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [&context.name, &context.place, &context.full]
            .iter()
            .any(|field| field.to_lowercase().contains(&query))
}

/// Draws the switcher under `card` when it is open and returns the pick.
pub(super) fn show(
    ui: &Ui,
    theme: &Theme,
    card: &Response,
    contexts: &[ContextView],
    current: Option<&ContextId>,
) -> Option<SwitcherPick> {
    let mut pick = None;
    let id = Id::new(POPUP_ID);
    Popup::from_toggle_button_response(card)
        .id(id)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(430.0)
        .show(|ui| {
            ui.set_width(430.0);
            pick = body(ui, theme, contexts, current);
        });
    if pick.is_some() || (Popup::is_id_open(ui.ctx(), id) && esc_pressed(ui)) {
        Popup::close_id(ui.ctx(), id);
    }
    pick
}

fn esc_pressed(ui: &Ui) -> bool {
    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
}

fn body(
    ui: &mut Ui,
    theme: &Theme,
    contexts: &[ContextView],
    current: Option<&ContextId>,
) -> Option<SwitcherPick> {
    let p = &theme.palette;
    let mut pick = None;
    ui.label(RichText::new("Switch context").size(12.0).color(p.ink_3));
    let mut query: String = ui.data_mut(|d| d.get_temp(query_id()).unwrap_or_default());
    let field = ui.add(
        TextEdit::singleline(&mut query)
            .hint_text(format!(
                "Search {} contexts by name, region or ARN",
                contexts.len()
            ))
            .desired_width(f32::INFINITY),
    );
    field.request_focus();
    ui.data_mut(|d| d.insert_temp(query_id(), query.clone()));
    let shown: Vec<(usize, &ContextView)> = contexts
        .iter()
        .enumerate()
        .filter(|(_, c)| matches(c, &query))
        .collect();
    if ui.input(|i| i.key_pressed(Key::Enter))
        && let Some((_, first)) = shown.first()
    {
        pick = Some(SwitcherPick::Context(first.id.clone()));
    }
    egui::ScrollArea::vertical()
        .max_height(420.0)
        .show(ui, |ui| {
            if shown.is_empty() {
                ui.label(
                    RichText::new(
                        "No context matches. Search covers the name, where it runs and the full \
                     kubeconfig name.",
                    )
                    .color(p.ink_3),
                );
            }
            for (index, context) in &shown {
                if row(ui, theme, *index, context, current == Some(&context.id)).clicked() {
                    pick = Some(SwitcherPick::Context(context.id.clone()));
                }
            }
        });
    ui.separator();
    ui.horizontal(|ui| {
        let manage = ui.add(egui::Button::new(
            RichText::new(format!("{}  Manage connections", icons::PLUGS_CONNECTED)).size(12.0),
        ));
        manage.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Manage connections"));
        if manage.clicked() {
            pick = Some(SwitcherPick::Manage);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new("close").size(12.0).color(p.ink_3));
            crate::keymap::view::kbd(ui, p, "Esc");
            ui.label(RichText::new("switch").size(12.0).color(p.ink_3));
            crate::keymap::view::kbd(ui, p, "Enter");
        });
    });
    pick
}

/// One row: badge, name (and "current"), where it runs, the full name, the ring's words and the
/// Alt key. The whole row is one button named "Switch to <name>".
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn row(ui: &mut Ui, theme: &Theme, index: usize, c: &ContextView, current: bool) -> Response {
    let p = &theme.palette;
    let fill = if current { p.accent_soft } else { p.sheet };
    let frame = egui::Frame::new()
        .fill(fill)
        .corner_radius(theme.radii.m)
        .inner_margin(Margin::symmetric(8, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                badge(ui, c);
                let text_w = (ui.available_width() - 90.0).max(80.0);
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(middle_ellipsis(&c.name, NAME_CHARS))
                                .font(theme::medium_font(13.0))
                                .color(p.ink),
                        );
                        if current {
                            ui.label(RichText::new("current").size(11.0).color(p.accent));
                        }
                    });
                    ui.label(RichText::new(place_line(c)).size(12.0).color(p.ink_3));
                    ui.label(
                        RichText::new(middle_ellipsis(&c.full, FULL_CHARS))
                            .font(FontId::monospace(11.0))
                            .color(p.ink_3),
                    );
                });
                ui.with_layout(Layout::top_down(Align::Max), |ui| {
                    let color = ring_color(p, c.status.health).unwrap_or(p.ink_3);
                    ui.label(RichText::new(&c.status.note).size(12.0).color(color));
                    if let Some(n) = alt_key(index) {
                        crate::keymap::view::kbd(ui, p, &n);
                    }
                });
            });
        });
    let response = frame.response.interact(Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            theme.radii.m,
            Stroke::new(1.0, p.line),
            egui::StrokeKind::Inside,
        );
    }
    let name = middle_ellipsis(&c.name, NAME_CHARS);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            true,
            current,
            format!("Switch to {name}"),
        )
    });
    response.on_hover_text(c.name_tip())
}

fn badge(ui: &mut Ui, c: &ContextView) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    ui.painter().rect_filled(rect, 8, c.color);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        &c.short,
        theme::semibold_font(10.5),
        egui::Color32::WHITE,
    );
}

/// The colour of a context's health words; `None` for a context not opened (drawn grey).
fn ring_color(p: &theme::Palette, health: RailHealth) -> Option<egui::Color32> {
    match health {
        RailHealth::Ok => Some(p.ok),
        RailHealth::Bad => Some(p.bad),
        RailHealth::Warn => Some(p.warn),
        RailHealth::NotOpened => None,
    }
}

/// "where it runs[, protected]", the mock's `sec`.
fn place_line(c: &ContextView) -> String {
    if c.protected {
        format!("{}, protected", c.place)
    } else {
        c.place.clone()
    }
}

/// "Alt N" for the first nine contexts, which Alt+1 to Alt+9 open.
fn alt_key(index: usize) -> Option<String> {
    (index < 9).then(|| format!("Alt {}", index.saturating_add(1)))
}
