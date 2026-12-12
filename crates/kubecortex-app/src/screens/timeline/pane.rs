//! The Timeline's side pane: an object's rows in the feed with Open in its list, or the list of
//! what could not be read (events forbidden in some namespaces) with the rule that grants it.

use super::rows::{chip, summary_job};
use super::{Key, target_of};
use crate::screens::pill::pill;
use crate::screens::{Feeds, Request};
use crate::shell::{ContentCtx, format_hms};
use crate::theme;
use egui::{Label, RichText, Ui};
use kubecortex_api::timeline::{TimelineFilter, TimelineView, rows_of};
use kubecortex_core::{ContextId, sanitize_log_text};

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
    let _ = (feeds, context, filter);
    match key {
        Key::Read => read(ui, ctx, missing),
        Key::Object {
            namespace,
            kind,
            name,
        } => object(ui, ctx, (namespace.as_deref(), kind, name), view, out),
    }
}

fn object(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (namespace, kind, name): (Option<&str>, &str, &str),
    view: &TimelineView,
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    ui.add_space(4.0);
    ui.label(
        RichText::new(sanitize_log_text(name.to_owned()))
            .font(theme::semibold_font(16.0))
            .color(p.ink),
    );
    ui.label(
        RichText::new(format!(
            "{}, {}",
            sanitize_log_text(kind.to_owned()),
            namespace.map_or_else(
                || "cluster-scoped".to_owned(),
                |n| sanitize_log_text(n.to_owned())
            )
        ))
        .color(p.ink_3),
    );
    if let Some(target) = target_of(namespace, kind, name) {
        let words = match &target {
            crate::screens::events::Target::Pod { .. } => "Open in Pods".to_owned(),
            crate::screens::events::Target::Screen(item) => format!("Open in {}", item.title()),
        };
        ui.add_space(6.0);
        if ui
            .button(format!(
                "{} {words}",
                egui_phosphor::regular::ARROW_SQUARE_OUT
            ))
            .clicked()
        {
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
