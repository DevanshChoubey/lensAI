//! The Timeline's side pane: an object's rows in the feed with Open in its list, or the list of
//! what could not be read (events forbidden in some namespaces) with the rule that grants it.

use super::rows::{chip, summary_job};
use super::{Key, target_of};
use crate::screens::pill::{PillTone, pill};
use crate::screens::{Feeds, Request};
use crate::shell::{ContentCtx, NavItem, format_hms};
use crate::theme;
use egui::{Align2, CornerRadius, FontId, Frame, Label, Margin, RichText, Sense, Ui, vec2};
use kubecortex_api::timeline::{TimelineFilter, TimelineView, rows_of};
use kubecortex_core::{ContextId, QueryResult, sanitize_log_text};

const EVENTS_RULE: &str =
    "- apiGroups: [\"\"]\n  resources: [\"events\"]\n  verbs: [\"list\", \"watch\"]";

/// Draws the pane for `key`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    key: &Key,
    (view, missing): (&TimelineView, &[String]),
    (feeds, context, filter): (&Feeds<'_>, &ContextId, &TimelineFilter),
    out: &mut Vec<Request>,
) {
    let _ = (context, filter);
    // `.dhead{padding:16px 16px 12px}`, `.dsec{padding:14px 16px}`: the pane's content sits 16
    // points in from its divider, as the other object panes'.
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 8,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match key {
                Key::Read => read(ui, ctx, missing),
                Key::Object {
                    namespace,
                    kind,
                    name,
                } => object(
                    ui,
                    ctx,
                    (namespace.as_deref(), kind, name),
                    (view, feeds),
                    out,
                ),
            }
        });
}

/// The glyph of `kind`'s list in the sidebar (the mock's `ICONS[list]`), a cube for the others.
fn icon_of(namespace: Option<&str>, kind: &str, name: &str) -> &'static str {
    match target_of(namespace, kind, name) {
        Some(crate::screens::events::Target::Pod { .. }) => NavItem::Pods.icon(),
        Some(crate::screens::events::Target::Screen(item)) => item.icon(),
        None => theme::icons::CUBE,
    }
}

/// A Deployment's "ready/desired ready" chip from the deployments the app watches; `None` for
/// other kinds and before the read answers.
fn ready_chip(
    feeds: &Feeds<'_>,
    namespace: Option<&str>,
    kind: &str,
    name: &str,
) -> Option<(String, PillTone)> {
    if kind != "Deployment" {
        return None;
    }
    let QueryResult::Value(s) = feeds.deployments.result? else {
        return None;
    };
    let d = s
        .value
        .iter()
        .find(|d| Some(d.namespace.as_str()) == namespace && d.name == name)?;
    let tone = if d.ready < d.desired {
        PillTone::Bad
    } else {
        PillTone::Ok
    };
    Some((format!("{}/{} ready", d.ready, d.desired), tone))
}

/// `paneHead`: the icon tile, "Kind in ns on context", the name and the ready chip.
fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (namespace, kind, name): (Option<&str>, &str, &str),
    feeds: &Feeds<'_>,
) {
    let p = ctx.theme.palette;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), p.accent_soft);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon_of(namespace, kind, name),
            FontId::proportional(19.0),
            p.accent,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let kind = sanitize_log_text(kind.to_owned());
                let words = match namespace {
                    Some(ns) => format!("{kind} in {} on", sanitize_log_text(ns.to_owned())),
                    None => format!("{kind}, cluster-scoped, on"),
                };
                ui.label(RichText::new(words).size(12.0).color(p.ink_3));
                if let Some(context) = ctx.context() {
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().rect_filled(dot, 2.0, context.color);
                    ui.label(
                        RichText::new(context.name_cut(crate::shell::CONTEXT_CHIP_CHARS))
                            .size(12.0)
                            .color(p.ink_2),
                    )
                    .on_hover_text(context.name_tip());
                }
            });
            ui.add(
                Label::new(
                    RichText::new(sanitize_log_text(name.to_owned()))
                        .font(theme::semibold_font(15.0))
                        .color(p.ink),
                )
                .wrap(),
            );
            if let Some((words, tone)) = ready_chip(feeds, namespace, kind, name) {
                pill(ui, &p, tone, &words);
            }
        });
    });
}

fn object(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (namespace, kind, name): (Option<&str>, &str, &str),
    (view, feeds): (&TimelineView, &Feeds<'_>),
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    head(ui, ctx, (namespace, kind, name), feeds);
    if let Some(target) = target_of(namespace, kind, name) {
        let words = match &target {
            crate::screens::events::Target::Pod { .. } => "Open in Pods".to_owned(),
            crate::screens::events::Target::Screen(item) => format!("Open in {}", item.title()),
        };
        ui.add_space(12.0);
        let r = ui.button(format!(
            "{} {words}",
            egui_phosphor::regular::ARROW_SQUARE_OUT
        ));
        // The accessible name is the words; the glyph is decoration.
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &words));
        if r.clicked() {
            out.push(Request::Open(target));
        }
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new("In this timeline")
            .font(theme::semibold_font(13.0))
            .color(p.ink),
    );
    ui.add_space(4.0);
    let mine = rows_of(view, (namespace, kind, name));
    if mine.is_empty() {
        ui.label(RichText::new("Nothing about this object in the range shown.").color(p.ink_3));
    }
    for row in mine {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(format_hms(row.at, ctx.view.zone)).color(p.ink_2));
            let (label, tone) = chip(row);
            pill(ui, &p, tone, label);
            ui.add(Label::new(summary_job(ui, &theme, row)).wrap());
        });
        ui.separator();
    }
    ui.add_space(6.0);
    ui.add(
        Label::new(
            RichText::new(format!(
                "{}Saved changes are kept for 7 days; none are saved from before the app first read this context. The object's own History tab shows the same entries with their diffs. ({})",
                if kind == "Pod" || kind == "Job" { "Events only: " } else { "" },
                where_text_for(namespace, kind)
            ))
            .size(12.0)
            .color(p.ink_3),
        )
        .wrap(),
    );
}

fn where_text_for(namespace: Option<&str>, kind: &str) -> String {
    match namespace {
        Some(ns) => format!("{kind}, {ns}"),
        None => format!("{kind}, cluster-scoped"),
    }
}

fn read(ui: &mut Ui, ctx: &ContentCtx<'_>, missing: &[String]) {
    let theme = ctx.theme;
    let p = theme.palette;
    ui.add_space(4.0);
    ui.label(
        RichText::new("What was not read")
            .font(theme::semibold_font(16.0))
            .color(p.ink),
    );
    ui.label(RichText::new("Timeline reads").color(p.ink_3));
    ui.add_space(8.0);
    for m in missing {
        ui.label(
            RichText::new(sanitize_log_text(m.clone()))
                .monospace()
                .color(p.ink),
        );
    }
    ui.add_space(8.0);
    ui.add(
        Label::new(
            RichText::new(
                "The API server refused to list events in the places named above. Nothing is shown for those events, and they are not counted as zero. Spec and status changes come from each object's own read, which your account can read there. A cluster admin can grant events with a Role in each namespace:",
            )
            .color(p.ink_3),
        )
        .wrap(),
    );
    ui.add_space(4.0);
    ui.label(RichText::new(EVENTS_RULE).monospace().color(p.ink));
}
