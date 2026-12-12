//! The deployment detail panel (`kindDetail` for deployments in `design/mock/index.html`): head
//! with Scale and Restart, the facts, and the conditions. Everything shown is on the row
//! (rule C5). The mock's `ReplicaSets`, pods, Roll back, Delete and the progress-deadline
//! countdown are not sourced in this wave and are left out, not faked (`docs/plans/wave-3.md`).

use super::words::{rollout_detail, rollout_label, rollout_tone, strategy_long};
use super::{RowKey, list};
use crate::jobs::{self, Job};
use crate::screens::metrics::object_tab::{ObjectTab, WITH_HISTORY, pane_body, pane_tabs};
use crate::screens::object_details;
use crate::screens::pill::pill;
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align2, Button, CornerRadius, FontId, Frame, Grid, Margin, RichText, Sense, Stroke, Ui, vec2,
};
use kubecortex_core::{
    Action, ConditionStatus, DeploymentCondition, DeploymentRow, ObjectRef, ResourceKind,
    RolloutState, age_since,
};

/// What the user did in the panel.
#[derive(Debug)]
pub(super) enum Event {
    /// The close button.
    Close,
    /// Scale or Restart: ask the app to confirm it.
    Confirm(Action, ObjectRef),
    /// Edit: open the Edit YAML screen for it.
    Edit(ObjectRef),
    /// Compare with...: open Compare with this deployment on side A.
    Compare(ObjectRef),
}

/// Draws the panel for `key`. `row` is that deployment in the latest list, or `None` when the
/// list no longer has it.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &RowKey,
    row: Option<&DeploymentRow>,
    (tab, metrics): (&mut ObjectTab, impl FnOnce(&mut Ui)),
    api: &kubecortex_api::Api,
) -> Option<Event> {
    let mut event = None;
    egui::ScrollArea::vertical()
        .id_salt("deployment-detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            match row {
                Some(row) => {
                    head(ui, ctx, row, api, &mut event);
                    pane_tabs(ui, &ctx.theme, tab, &WITH_HISTORY);
                    match tab {
                        ObjectTab::Overview => {
                            facts(ui, ctx, row);
                            notice(ui, &ctx.theme, row);
                            let of = ObjectRef {
                                context: key.context.clone(),
                                namespace: Some(key.namespace.clone()),
                                kind: ResourceKind::Deployment,
                                name: key.name.clone(),
                            };
                            let read = object_details::read(ui.ctx(), api, ctx.view.now, &of);
                            // Until the whole object is read, the list's row has these.
                            if read.value().is_none() {
                                conditions(ui, ctx, row);
                            }
                            object_details::show_in(ui, ctx, &of.context, &read);
                            section(ui, &ctx.theme, |ui| {
                                crate::screens::best_practice::section(
                                    ui,
                                    ctx,
                                    api,
                                    &kubecortex_core::WorkloadId {
                                        kind: kubecortex_core::CheckedKind::Deployment,
                                        namespace: key.namespace.clone(),
                                        name: key.name.clone(),
                                    },
                                );
                            });
                        }
                        ObjectTab::Metrics => pane_body(ui, spacing, metrics),
                        // Workloads have no Path tab; their tab bar never selects it.
                        ObjectTab::Path => {}
                        ObjectTab::History => {
                            let of = ObjectRef {
                                context: key.context.clone(),
                                namespace: Some(key.namespace.clone()),
                                kind: ResourceKind::Deployment,
                                name: key.name.clone(),
                            };
                            pane_body(ui, spacing, |ui| {
                                crate::screens::history_tab::show(
                                    ui,
                                    (&ctx.theme, ctx.view.zone),
                                    api,
                                    &of,
                                );
                            });
                        }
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

/// The icon, "Deployment in <ns> on <context>", the name, the close button and the actions.
fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    row: &DeploymentRow,
    api: &kubecortex_api::Api,
    event: &mut Option<Event>,
) {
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
                    theme::icons::CUBE,
                    FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    crumb(ui, ctx, row);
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
                jobs::buttons(ui, theme, &target, &[Job::Logs]);
                let allowed = jobs::allowed(ui.ctx());
                if allowed && ui.add(action_button(theme, "Scale")).clicked() {
                    *event = Some(Event::Confirm(
                        Action::ScaleDeployment {
                            replicas: row.desired,
                        },
                        target.clone(),
                    ));
                }
                if allowed && ui.add(action_button(theme, "Restart")).clicked() {
                    *event = Some(Event::Confirm(Action::RestartDeployment, target.clone()));
                }
                crate::jobs_w40::buttons(ui, theme, api, &target, None);
                if ui.add(action_button(theme, "Edit")).clicked() {
                    *event = Some(Event::Edit(target.clone()));
                }
                if ui
                    .add(action_button(theme, "Compare with\u{2026}"))
                    .clicked()
                {
                    *event = Some(Event::Compare(target.clone()));
                }
                jobs::ai_button(ui, theme, &target, false, false);
                jobs::buttons(ui, theme, &target, &[Job::Delete]);
            });
            if let Some(target) = list::target_of(ctx, row) {
                jobs::note(ui, theme, &target, &[Job::Scale, Job::Restart, Job::Delete]);
            }
        });
}

fn action_button<'a>(theme: &Theme, text: &'a str) -> Button<'a> {
    let p = theme.palette;
    Button::new(RichText::new(text).color(p.ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height))
}

/// `.crumbs`: "Deployment in checkout on <swatch> staging-eu".
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &DeploymentRow) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(format!("Deployment in {} on", row.namespace))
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
fn facts(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &DeploymentRow) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        Grid::new("deployment-facts")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(object_details::key_width(ui))
            .show(ui, |ui| {
                let label = |ui: &mut Ui, text: &str| {
                    ui.label(RichText::new(text).color(p.ink_3));
                };
                label(ui, "Ready");
                pill(
                    ui,
                    &p,
                    rollout_tone(&row.rollout),
                    &format!("{}/{}", row.ready, row.desired),
                );
                ui.end_row();
                label(ui, "Rollout");
                let response = pill(ui, &p, rollout_tone(&row.rollout), &rollout_label(row));
                if let Some(detail) = rollout_detail(&row.rollout) {
                    response.on_hover_text(detail);
                }
                ui.end_row();
                for (name, value) in [
                    ("Desired", row.desired),
                    ("Up to date", row.updated),
                    ("Available", row.available),
                ] {
                    label(ui, name);
                    ui.label(RichText::new(value.to_string()).color(p.ink));
                    ui.end_row();
                }
                label(ui, "Strategy");
                ui.add(
                    egui::Label::new(RichText::new(strategy_long(&row.strategy)).color(p.ink))
                        .wrap(),
                );
                ui.end_row();
                label(ui, "Image");
                ui.vertical(|ui| {
                    for image in &row.images {
                        ui.add(
                            egui::Label::new(
                                RichText::new(image)
                                    .font(FontId::monospace(12.0))
                                    .color(p.ink),
                            )
                            .wrap(),
                        );
                    }
                });
                ui.end_row();
                label(ui, "Age");
                ui.label(RichText::new(age_text(ctx, row)).color(p.ink));
                ui.end_row();
            });
    });
}

fn age_text(ctx: &ContentCtx<'_>, row: &DeploymentRow) -> String {
    row.created.map_or_else(
        || "unknown".to_owned(),
        |created| age_since(created, ctx.view.now),
    )
}

/// For a rollout that is stuck or failing, the backend's own message from the condition that
/// says so. The mock's "progress deadline passes in 4 min" has no source here, so it is not shown.
fn notice(ui: &mut Ui, theme: &Theme, row: &DeploymentRow) {
    let (title, kind) = match &row.rollout {
        RolloutState::Stalled => ("Rollout stalled", "Progressing"),
        RolloutState::ReplicaFailure { .. } => ("Replica failure", "ReplicaFailure"),
        RolloutState::Complete
        | RolloutState::InProgress
        | RolloutState::Other(_)
        | RolloutState::Unknown => return,
    };
    let message = row
        .conditions
        .iter()
        .find(|c| c.kind == kind)
        .map(|c| c.message.clone())
        .filter(|m| !m.is_empty());
    let p = theme.palette;
    section(ui, theme, |ui| {
        Frame::new()
            .fill(p.bad_soft)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(theme.radii.l))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
                if let Some(message) = message {
                    ui.add(egui::Label::new(RichText::new(message).color(p.ink)).wrap());
                }
            });
    });
}

fn status_word(status: &ConditionStatus) -> String {
    match status {
        ConditionStatus::True => "True".to_owned(),
        ConditionStatus::False => "False".to_owned(),
        ConditionStatus::Unknown => "Unknown".to_owned(),
        ConditionStatus::Other(other) => other.clone(),
    }
}

/// The conditions as the API reports them: type, status, reason, how long ago, and the message.
fn conditions(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &DeploymentRow) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        ui.label(
            RichText::new("Conditions")
                .font(theme::semibold_font(13.0))
                .color(p.ink_2),
        );
        ui.add_space(10.0);
        if row.conditions.is_empty() {
            ui.label(RichText::new("The deployment reports no conditions.").color(p.ink_3));
            return;
        }
        for condition in &row.conditions {
            condition_row(ui, ctx, condition);
        }
    });
}

fn condition_row(ui: &mut Ui, ctx: &ContentCtx<'_>, condition: &DeploymentCondition) {
    let p = ctx.theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(&condition.kind).color(p.ink));
        ui.label(RichText::new(status_word(&condition.status)).color(p.ink_2));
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
    ui.add_space(8.0);
}

/// The deployment is not in the latest list: deleted, or the scope changed. Said plainly; the
/// panel shows nothing it cannot back.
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
                    "The latest list does not have it: it was deleted, or the namespace scope \
                     no longer covers it. Nothing is shown from before.",
                )
                .color(p.ink_3),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        if ui.add(action_button(theme, "Close")).clicked() {
            *event = Some(Event::Close);
        }
    });
}
