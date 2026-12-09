//! The node detail panel (`kindDetail` for nodes in `design/mock/index.html`): head with Cordon
//! or Uncordon and Drain, the facts, the conditions and the taints. Everything shown is on the
//! row or from the engine (rule C5). Use and history are on the Metrics tab (Wave 17). Requests,
//! labels and the rest are `object_details` (Wave 25). Left out, not faked: Kubelet log (not in
//! the action set).

use super::words::{
    PodCounts, condition_status_word, condition_tone, pods_text, roles_text, status_detail,
    status_label, status_tone, taint_text, taint_tone, version_text,
};
use super::{RowKey, list};
use crate::screens::metrics::object_tab::{OVERVIEW_METRICS, ObjectTab, pane_body, pane_tabs};
use crate::screens::object_details;
use crate::screens::pill::pill;
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align2, Button, CornerRadius, FontId, Frame, Grid, Margin, RichText, Sense, Stroke, Ui, vec2,
};
use kubecortex_core::{Action, NodeCondition, NodeRow, ObjectRef, age_since};

/// What the user did in the panel.
#[derive(Debug)]
pub(super) enum Event {
    /// The close button.
    Close,
    /// Cordon, Uncordon or Drain: ask the app to confirm it.
    Confirm(Action, ObjectRef),
    /// Edit: open the Edit YAML screen for it.
    Edit(ObjectRef),
    /// Node shell: ask the app to open a privileged shell on it, after the confirmation.
    Shell(ObjectRef),
}

/// Draws the panel for `key`. `row` is that node in the latest list, or `None` when the list no
/// longer has it.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &RowKey,
    row: Option<&NodeRow>,
    counts: &PodCounts,
    (tab, metrics): (&mut ObjectTab, impl FnOnce(&mut Ui)),
    api: &kubecortex_api::Api,
) -> Option<Event> {
    let mut event = None;
    egui::ScrollArea::vertical()
        .id_salt("node-detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            match row {
                Some(row) => {
                    head(ui, ctx, row, &mut event);
                    pane_tabs(ui, &ctx.theme, tab, &OVERVIEW_METRICS);
                    match tab {
                        ObjectTab::Overview => {
                            facts(ui, ctx, row, counts);
                            let Some(of) = list::target_of(ctx, row) else {
                                return;
                            };
                            let read = object_details::read(ui.ctx(), api, ctx.view.now, &of);
                            // Until the whole node is read, the list's row has these.
                            if read.value().is_none() {
                                conditions(ui, ctx, row);
                                taints(ui, ctx, row);
                            }
                            object_details::show_in(ui, ctx, &of.context, &read);
                        }
                        ObjectTab::Metrics => pane_body(ui, spacing, metrics),
                        // Not a tab of a node (no such button); nodes are not recorded.
                        // Nodes have no Path tab; their tab bar never selects it.
                        ObjectTab::Path => {}
                        ObjectTab::History => pane_body(ui, spacing, |ui| {
                            ui.label("Changes to nodes are not recorded.");
                        }),
                    }
                }
                None => gone(ui, &ctx.theme, key, &mut event),
            }
        });
    event
}

fn section(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let p = theme.palette;
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response
        .rect;
    // `.dsec{border-bottom:1px solid var(--line)}`.
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
}

fn heading(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink_2),
    );
    ui.add_space(10.0);
}

/// The icon, "Node on <context>", the name, the close button and the actions.
fn head(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &NodeRow, event: &mut Option<Event>) {
    let theme = &ctx.theme;
    let p = theme.palette;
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
                    Align2::CENTER_CENTER,
                    theme::icons::HARD_DRIVES,
                    FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    crumb(ui, ctx);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&row.name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let Some(target) = list::target_of(ctx, row) else {
                    return;
                };
                let cordon = list::cordon_action(row);
                if ui.add(action_button(theme, cordon.verb(), false)).clicked() {
                    *event = Some(Event::Confirm(cordon, target.clone()));
                }
                if ui.add(action_button(theme, "Drain", true)).clicked() {
                    *event = Some(Event::Confirm(Action::DrainNode, target.clone()));
                }
                if ui.add(action_button(theme, "Edit", false)).clicked() {
                    *event = Some(Event::Edit(target.clone()));
                }
                if ui.add(action_button(theme, "Node shell", true)).clicked() {
                    *event = Some(Event::Shell(target));
                }
            });
        });
}

/// `.btn`, and `.btn.danger` (red text) for the destructive one.
fn action_button<'a>(theme: &Theme, text: &'a str, danger: bool) -> Button<'a> {
    let p = theme.palette;
    let ink = if danger { p.bad } else { p.ink };
    Button::new(RichText::new(text).color(ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height))
}

/// `.crumbs`: "Node on <swatch> staging-eu".
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new("Node, cluster-scoped, on")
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

/// `dl.facts`: label and value pairs.
fn facts(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &NodeRow, counts: &PodCounts) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        Grid::new("node-facts")
            .num_columns(2)
            .spacing([14.0, 2.0])
            .min_col_width(object_details::key_width(ui))
            .show(ui, |ui| {
                let label = |ui: &mut Ui, text: &str| {
                    ui.label(RichText::new(text).color(p.ink_3));
                };
                label(ui, "Status");
                let response = pill(ui, &p, status_tone(row), &status_label(row));
                if let Some(detail) = status_detail(row) {
                    response.on_hover_text(detail);
                }
                ui.end_row();
                label(ui, "Roles");
                ui.label(RichText::new(roles_text(row)).color(p.ink));
                ui.end_row();
                label(ui, "Zone");
                ui.label(RichText::new(row.zone.as_deref().unwrap_or("not set")).color(p.ink));
                ui.end_row();
                label(ui, "Kubelet");
                ui.label(RichText::new(version_text(row)).color(p.ink));
                ui.end_row();
                label(ui, "Internal IP");
                ui.label(
                    RichText::new(row.internal_ip.as_deref().unwrap_or("not reported"))
                        .color(p.ink),
                );
                ui.end_row();
                label(ui, "Pods");
                let (text, why) = pods_text(counts, row);
                let response = ui.label(RichText::new(text).color(p.ink));
                if let Some(why) = why {
                    response.on_hover_text(why);
                }
                ui.end_row();
                label(ui, "Age");
                let age = row.created.map_or_else(
                    || "unknown".to_owned(),
                    |created| age_since(created, ctx.view.now),
                );
                ui.label(RichText::new(age).color(p.ink));
                ui.end_row();
            });
    });
}

/// The conditions as the API reports them: type, status, how long ago, the reason and message.
fn conditions(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &NodeRow) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        heading(ui, &ctx.theme, "Conditions");
        if row.conditions.is_empty() {
            ui.label(RichText::new("The node reports no conditions.").color(p.ink_3));
            return;
        }
        for condition in &row.conditions {
            condition_row(ui, ctx, condition);
        }
    });
}

fn condition_row(ui: &mut Ui, ctx: &ContentCtx<'_>, condition: &NodeCondition) {
    let p = ctx.theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(&condition.kind).color(p.ink));
        pill(
            ui,
            &p,
            condition_tone(condition),
            &condition_status_word(&condition.status),
        );
        if !condition.reason.is_empty() {
            ui.label(RichText::new(&condition.reason).color(p.ink_3));
        }
        if let Some(at) = condition.last_transition {
            ui.label(
                RichText::new(format!("{} ago", age_since(at, ctx.view.now)))
                    .size(12.0)
                    .color(p.ink_3),
            );
        }
    });
    if !condition.message.is_empty() {
        ui.add(
            egui::Label::new(RichText::new(&condition.message).size(12.0).color(p.ink_3)).wrap(),
        );
    }
    ui.add_space(4.0);
}

/// Every taint the node has, as the API lists them, including the one a cordon adds.
fn taints(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &NodeRow) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        heading(ui, &ctx.theme, "Taints");
        if row.taints.is_empty() {
            ui.label(RichText::new("None").color(p.ink_3));
            return;
        }
        ui.spacing_mut().item_spacing.y = 6.0;
        for taint in &row.taints {
            pill(ui, &p, taint_tone(taint), &taint_text(taint));
        }
    });
}

/// The node is not in the latest list: deleted, or the list changed. Said plainly; the panel
/// shows nothing it cannot back.
fn gone(ui: &mut Ui, theme: &Theme, key: &RowKey, event: &mut Option<Event>) {
    let p = theme.palette;
    section(ui, theme, |ui| {
        ui.label(
            RichText::new(format!("{} is no longer listed", key.name))
                .font(theme::semibold_font(14.0))
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "The latest list does not have it: it was deleted from the cluster. Nothing \
                     is shown from before.",
                )
                .color(p.ink_3),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        if ui.add(action_button(theme, "Close", false)).clicked() {
            *event = Some(Event::Close);
        }
    });
}
