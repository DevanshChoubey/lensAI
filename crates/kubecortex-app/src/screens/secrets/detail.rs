//! The detail panel of one secret (the secrets part of `kindDetail` in the mock): the head, the
//! facts and the keys with their sizes. Each key has a Reveal button; the one revealed key shows
//! its value, a countdown and Hide.
//!
//! The value is drawn from the borrowed [`SecretValue`] and goes nowhere else (rule D7): UTF-8 if
//! it is valid, otherwise "binary, N bytes", never a lossy guess; as a label that cannot be
//! selected, so our code offers no way to copy it; with no tooltip, no id and no log line. The
//! countdown is a label of its own, so the value is never part of any other text.
//!
//! Left out, not faked: "Used by" (no engine source), and Edit (it would show the values).

use super::{Key, Request};
use crate::confirm::{RevealView, ShownView};
use crate::jobs::{self, Job};
use crate::screens::object_details;
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align, Button, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
    WidgetInfo, WidgetType, vec2,
};
use kubecortex_core::{ObjectRef, ResourceKind, SecretKey, SecretRow, SecretValue, age_since};

/// Draws the panel for the secret `row`, which is `key`'s object in the latest list.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &Key,
    row: &SecretRow,
    (reveal, api): (RevealView<'_>, &kubecortex_api::Api),
    out: &mut Vec<Request>,
) {
    ScrollArea::vertical()
        .id_salt("secret-detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            head(ui, ctx, key);
            facts(ui, ctx, row);
            if row.type_ == "kubernetes.io/tls" {
                section(ui, &ctx.theme, |ui| {
                    super::certs::section(ui, ctx, api, key);
                });
            }
            keys(ui, ctx, key, row, reveal, out);
            let of = key.object();
            let read = object_details::read(ui.ctx(), api, ctx.view.now, &of);
            object_details::show_in(ui, ctx, &of.context, &read);
        });
}

/// The panel of a TLS Secret that the Certificates view lists but the Secrets list does not show
/// (the two are separate reads): the head and its Certificate section, no keys.
pub(super) fn certificate_only(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &Key,
    api: &kubecortex_api::Api,
) {
    ScrollArea::vertical()
        .id_salt("secret-detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            head(ui, ctx, key);
            section(ui, &ctx.theme, |ui| {
                super::certs::section(ui, ctx, api, key);
            });
        });
}

/// The panel of a secret the latest list does not have.
pub(super) fn gone(ui: &mut Ui, ctx: &ContentCtx<'_>, key: &Key) {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    head(ui, ctx, key);
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        ui.label(
            RichText::new(format!("{} is no longer listed", key.name))
                .font(theme::semibold_font(14.0))
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "The latest list does not have it: it was deleted from the cluster. \
                     Nothing is shown from before.",
                )
                .color(p.ink_3),
            )
            .wrap(),
        );
    });
}

/// A padded block with a rule under it (`.dsec`).
fn section(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response
        .rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, theme.palette.line),
    );
}

/// The key icon, "Secret in payments on <context>", the name and the close button.
fn head(ui: &mut Ui, ctx: &ContentCtx<'_>, key: &Key) {
    let p = ctx.theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(10), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    theme::icons::KEY,
                    egui::FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    crumb(ui, ctx, key);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&key.name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(12.0);
            let target = ObjectRef {
                context: key.context.clone(),
                namespace: Some(key.namespace.clone()),
                kind: ResourceKind::Secret,
                name: key.name.clone(),
            };
            jobs::buttons(ui, &ctx.theme, &target, &[Job::Delete]);
            jobs::note(ui, &ctx.theme, &target, &[Job::Delete]);
        });
}

/// `.crumbs`: "Secret in payments on <swatch> staging-eu".
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>, key: &Key) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(format!("Secret in {} on", key.namespace))
                .size(12.0)
                .color(p.ink_3),
        );
        if let Some(context) = ctx.context() {
            let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().rect_filled(rect, 2.0, context.color);
            ui.label(
                RichText::new(context.name_cut(crate::shell::CONTEXT_CHIP_CHARS))
                    .size(12.0)
                    .color(p.ink_2),
            )
            .on_hover_text(context.name_tip());
        }
    });
}

/// `dl.facts`: Type, Keys and Age.
fn facts(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &SecretRow) {
    let p = ctx.theme.palette;
    let age = row
        .created
        .map_or_else(|| "unknown".to_owned(), |at| age_since(at, ctx.view.now));
    section(ui, &ctx.theme, |ui| {
        egui::Grid::new("secret-facts")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(object_details::key_width(ui))
            .show(ui, |ui| {
                for (label, value) in [
                    ("Type", row.type_.clone()),
                    ("Keys", row.keys.len().to_string()),
                    ("Age", age),
                ] {
                    ui.label(RichText::new(label).color(p.ink_3));
                    ui.label(RichText::new(value).color(p.ink));
                    ui.end_row();
                }
            });
    });
}

/// The Data section: one block per key.
fn keys(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &Key,
    row: &SecretRow,
    reveal: RevealView<'_>,
    out: &mut Vec<Request>,
) {
    let theme = &ctx.theme;
    let p = theme.palette;
    section(ui, theme, |ui| {
        ui.label(
            RichText::new("Data")
                .font(theme::semibold_font(13.0))
                .color(p.ink_2),
        );
        ui.add_space(10.0);
        if row.keys.is_empty() {
            ui.label(RichText::new("This secret has no keys.").color(p.ink_3));
        }
        let target = key.object();
        for data_key in &row.keys {
            let shown = reveal
                .shown
                .filter(|s| s.target == &target && s.key == data_key.name);
            let again = reveal
                .gone
                .is_some_and(|(t, k)| t == &target && k == data_key.name);
            match key_block(ui, ctx, data_key, shown, again, reveal.busy) {
                Some(Pressed::Reveal) => out.push(Request::Reveal {
                    target: target.clone(),
                    key: data_key.name.clone(),
                }),
                Some(Pressed::Hide) => out.push(Request::HideReveal),
                None => {}
            }
            ui.add_space(10.0);
        }
        ui.add(
            egui::Label::new(
                RichText::new("Sizes come from the API. Values never reach logs or an AI tool.")
                    .size(12.0)
                    .color(p.ink_3),
            )
            .wrap(),
        );
    });
}

/// The button pressed in a key's block.
enum Pressed {
    Reveal,
    Hide,
}

/// One key: its name and size, the Reveal button, and, when revealed, the value, its countdown
/// and Hide.
fn key_block(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    data_key: &SecretKey,
    shown: Option<ShownView<'_>>,
    again: bool,
    busy: bool,
) -> Option<Pressed> {
    let p = ctx.theme.palette;
    let name = data_key.name.as_str();
    let mut pressed_button = None;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(name)
                .font(egui::FontId::monospace(13.0))
                .color(p.ink),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if shown.is_some() {
                if button(ui, &ctx.theme, "Hide", &format!("Hide key {name}"), true) {
                    pressed_button = Some(Pressed::Hide);
                }
            } else {
                if button(
                    ui,
                    &ctx.theme,
                    "Reveal",
                    &format!("Reveal key {name}"),
                    !busy,
                ) {
                    pressed_button = Some(Pressed::Reveal);
                }
                if again {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Hidden again.").color(p.ink_3));
                }
            }
        });
    });
    let size = if shown.is_some() {
        format!("{} bytes", data_key.bytes)
    } else {
        format!("hidden, {} bytes", data_key.bytes)
    };
    ui.label(
        RichText::new(size)
            .font(egui::FontId::monospace(12.0))
            .color(p.ink_3),
    );
    if let Some(view) = shown {
        value_box(ui, ctx, view);
    }
    pressed_button
}

/// A small button with an accessible name of its own.
fn button(ui: &mut Ui, theme: &Theme, text: &str, name: &str, enabled: bool) -> bool {
    let p = theme.palette;
    let button = Button::new(RichText::new(text).color(p.ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m));
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    response.clicked()
}

/// The value in a framed box, then the countdown on its own line.
fn value_box(ui: &mut Ui, ctx: &ContentCtx<'_>, view: ShownView<'_>) {
    let p = ctx.theme.palette;
    ui.add_space(6.0);
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(ctx.theme.radii.m))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt("secret-value")
                .max_height(160.0)
                .auto_shrink([false, true])
                .show(ui, |ui| draw_value(ui, ctx, view.value));
        });
    ui.add_space(4.0);
    ui.label(
        RichText::new(format!("hidden in {} s", view.seconds_left()))
            .size(12.0)
            .color(p.ink_3),
    );
}

/// The value as UTF-8 when it is valid, otherwise "binary, N bytes" (never a lossy guess). A
/// label that cannot be selected: nothing here copies it anywhere (rule D7).
fn draw_value(ui: &mut Ui, ctx: &ContentCtx<'_>, value: &SecretValue) {
    let p = ctx.theme.palette;
    match std::str::from_utf8(value.expose()) {
        Ok(text) => {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(egui::FontId::monospace(12.0))
                        .color(p.ink),
                )
                .selectable(false)
                .wrap(),
            );
        }
        Err(_) => {
            ui.label(
                RichText::new(format!("binary, {} bytes", value.len()))
                    .font(egui::FontId::monospace(12.0))
                    .color(p.ink_3),
            );
        }
    }
}
