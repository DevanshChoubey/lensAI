//! The detail panel of one row (`kindDetail` in `design/mock/index.html`): the head with the
//! kind, the namespace and the context, the facts, then the sections the backend sent: rows,
//! links, pills and notes. Everything shown is in the [`KindDetail`] `kubecortex-api` read (rule C5);
//! the panel maps cells to widgets and links to clicks.
//!
//! Edit opens the Edit YAML screen, and a Service's Forward opens the New forward dialog for it.
//! Logs, Scale, Restart and Delete are the engine's for the kind ([`crate::jobs`]). A `CronJob`'s
//! Trigger now and Suspend or Resume, and a workload's Set image, are Wave 40's
//! ([`crate::jobs_w40`]).

use super::cell;
use super::words::nav_item;
use super::{DetailRead, RowKey};
use crate::jobs::{self, Job};
use crate::screens::events::{Target, link_for_object};
use crate::screens::metrics::object_tab::{
    OVERVIEW_HISTORY, OVERVIEW_PATH_HISTORY, ObjectTab, WITH_HISTORY, pane_body, pane_tabs,
};
use crate::screens::object_details;
use crate::screens::pill::pill;
use crate::screens::states::{self, Tone as CardTone};
use crate::screens::{target_link, text_cell};
use crate::shell::ContentCtx;
use crate::theme::{self, Palette, Theme};
use egui::{Button, Frame, Grid, Margin, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use kubecortex_core::{
    Cell, DetailSection, KindDetail, KindList, KindRow, ObjectLink, ObjectRef, QueryError,
    QueryErrorKind, QueryResult, ResourceKind, SectionBody, Tone,
};

/// The hover text of a Service's Forward button.
const FORWARD_HINT: &str = "Forward a local port to this service";

/// What the user did in the panel.
#[derive(Debug)]
pub(super) enum Event {
    /// A link to an object that has somewhere to go.
    Open(Target),
    /// Edit: open the Edit YAML screen for the object.
    Edit(ObjectRef),
    /// Forward: open the New forward dialog for the Service.
    Forward(ObjectRef),
    /// View permissions: open Permissions for this `ServiceAccount`.
    Permissions(ObjectRef),
    /// Compare with...: open Compare with this object on side A (Service, `ConfigMap`).
    Compare(ObjectRef),
}

/// Draws the panel for `key`. `row` is that object in the latest list, or `None` when the list
/// no longer has it; `read` is the one-shot read of its detail, `None` before it was asked for.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    list: KindList,
    key: &RowKey,
    row: Option<&KindRow>,
    (read, api, path): (
        Option<&DetailRead>,
        &kubecortex_api::Api,
        &mut crate::screens::path_tab::PathTab,
    ),
    metrics: Option<(&mut ObjectTab, Option<impl FnOnce(&mut Ui)>)>,
) -> Option<Event> {
    let mut event = None;
    ScrollArea::vertical()
        .id_salt("kind-detail")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            head(ui, ctx, (list, key), (api, row), &mut event);
            if row.is_none() {
                gone(ui, &ctx.theme, key);
                return;
            }
            // Wave 17: workloads and claims have Overview and Metrics.
            match metrics {
                Some((tab, draw)) => {
                    let tabs: &[ObjectTab] = if draw.is_some() {
                        &WITH_HISTORY
                    } else if matches!(list, KindList::Services | KindList::Ingresses) {
                        &OVERVIEW_PATH_HISTORY
                    } else {
                        &OVERVIEW_HISTORY
                    };
                    pane_tabs(ui, &ctx.theme, tab, tabs);
                    match (tab, draw) {
                        (ObjectTab::Metrics, Some(draw)) => pane_body(ui, spacing, draw),
                        (ObjectTab::Overview, _) | (ObjectTab::Metrics, None) => {
                            body(ui, ctx, (read, api), &mut event);
                            workload_checks(ui, ctx, api, (list, key));
                        }
                        (ObjectTab::Path, _) => {
                            if let Some(of) = key.object() {
                                pane_body(ui, spacing, |ui| {
                                    path.show(ui, (&ctx.theme, ctx.view.zone), api, &of);
                                });
                            }
                        }
                        (ObjectTab::History, _) => {
                            if let Some(of) = key.object() {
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
                }
                None => body(ui, ctx, (read, api), &mut event),
            }
        });
    event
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

fn heading(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink_2),
    );
    ui.add_space(10.0);
}

/// The kind's icon beside "Service in <ns> on <context>" and the object's name.
fn title_row(ui: &mut Ui, ctx: &ContentCtx<'_>, list: KindList, key: &RowKey) {
    let p = ctx.theme.palette;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(10), p.accent_soft);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            nav_item(list).icon(),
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
}

/// The kind's icon, "Service in <ns> on <context>", the name and the close button.
fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (list, key): (KindList, &RowKey),
    (api, row): (&kubecortex_api::Api, Option<&KindRow>),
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
            title_row(ui, ctx, list, key);
            if let Some(target) = key.object() {
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    jobs::buttons(ui, theme, &target, &[Job::Logs, Job::Scale, Job::Restart]);
                    crate::jobs_w40::buttons(
                        ui,
                        theme,
                        api,
                        &target,
                        row.and_then(crate::jobs_w40::suspended),
                    );
                    let button = |label: &str| {
                        Button::new(RichText::new(label).color(p.ink))
                            .fill(p.sheet)
                            .stroke(Stroke::new(1.0, p.line_2))
                            .corner_radius(egui::CornerRadius::same(theme.radii.m))
                            .min_size(vec2(0.0, theme.spacing.control_height))
                    };
                    if target.kind == ResourceKind::ServiceAccount
                        && ui
                            .add(button("View permissions"))
                            .on_hover_text(
                                "Who has access: this account's bindings, rules and flags",
                            )
                            .clicked()
                    {
                        *event = Some(Event::Permissions(target.clone()));
                    }
                    if ui.add(button("Edit")).clicked() {
                        *event = Some(Event::Edit(target.clone()));
                    }
                    if matches!(target.kind, ResourceKind::Service | ResourceKind::ConfigMap)
                        && ui
                            .add(button("Compare with\u{2026}"))
                            .on_hover_text("Lists only objects of the same kind")
                            .clicked()
                    {
                        *event = Some(Event::Compare(target.clone()));
                    }
                    if target.kind == ResourceKind::Service
                        && ui
                            .add(button("Forward"))
                            .on_hover_text(FORWARD_HINT)
                            .clicked()
                    {
                        *event = Some(Event::Forward(target.clone()));
                    }
                    jobs::buttons(ui, theme, &target, &[Job::Delete]);
                });
                jobs::note(ui, theme, &target, &[Job::Scale, Job::Restart, Job::Delete]);
            }
        });
}

/// `.crumbs`: "Service in checkout on <swatch> staging-eu".
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>, key: &RowKey) {
    let p = ctx.theme.palette;
    let kind = key.kind.map_or("Object", |kind| kind.as_str());
    let place = key.namespace.as_ref().map_or_else(
        || format!("{kind}, cluster-scoped, on"),
        |namespace| format!("{kind} in {namespace} on"),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(place).size(12.0).color(p.ink_3));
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

/// The facts and sections of the read, or the state the read is in.
fn body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (read, api): (Option<&DetailRead>, &kubecortex_api::Api),
    event: &mut Option<Event>,
) {
    let theme = &ctx.theme;
    let context = ctx.context().map_or("this context", |c| c.name.as_str());
    let Some(read) = read else {
        reading(ui, theme, context, None);
        return;
    };
    ctx.freshness_line(ui, read.result.as_ref(), "this object", None);
    match &read.result {
        None if read.lost => card(
            ui,
            theme,
            CardTone::Bad,
            "The read stopped before it answered",
            "Nothing is shown, because nothing was read. Select the row again to read it.",
        ),
        None => reading(ui, theme, context, Some(read.asked)),
        Some(QueryResult::Value(snapshot)) => {
            states::partial_notice(ui, theme, "details", &snapshot.scope);
            let details = object_details::read(ui.ctx(), api, ctx.view.now, &read.target);
            value(ui, ctx, &snapshot.value, &details, event);
            object_details::show_in(ui, ctx, &read.target.context, &details);
        }
        Some(QueryResult::Unsupported { reason }) => card(
            ui,
            theme,
            CardTone::Warn,
            "Details are not supported here",
            reason,
        ),
        Some(QueryResult::Error(error)) => failed(ui, theme, context, error),
    }
}

/// A `StatefulSet`'s or `DaemonSet`'s Best practice section (Wave 39), from the report the Best
/// practice screen counts.
fn workload_checks(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    api: &kubecortex_api::Api,
    (list, key): (KindList, &RowKey),
) {
    let kind = if list == KindList::StatefulSets {
        kubecortex_core::CheckedKind::StatefulSet
    } else if list == KindList::DaemonSets {
        kubecortex_core::CheckedKind::DaemonSet
    } else {
        return;
    };
    let Some(of) = key.object() else {
        return;
    };
    let Some(namespace) = of.namespace else {
        return;
    };
    section(ui, &ctx.theme, |ui| {
        crate::screens::best_practice::section(
            ui,
            ctx,
            api,
            &kubecortex_core::WorkloadId {
                kind,
                namespace,
                name: of.name,
            },
        );
    });
}

fn card(ui: &mut Ui, theme: &Theme, tone: CardTone, title: &str, line: &str) {
    ui.add_space(12.0);
    Frame::new()
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            states::card(
                ui,
                theme,
                tone,
                theme::icons::WARNING,
                title,
                &[line.to_owned()],
            );
        });
}

fn reading(ui: &mut Ui, theme: &Theme, context: &str, asked: Option<std::time::SystemTime>) {
    ui.add_space(12.0);
    Frame::new()
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            let region = crate::skeleton::Region {
                what: "the details",
                from: context,
                since: asked,
            };
            crate::skeleton::block(ui, theme, &region, (8, false));
        });
}

/// The read failed; each kind says its own thing. Exhaustive (rule A3).
fn failed(ui: &mut Ui, theme: &Theme, context: &str, error: &QueryError) {
    let (tone, title, tail) = match error.kind {
        QueryErrorKind::Forbidden => (
            CardTone::Warn,
            "You cannot read this object here".to_owned(),
            format!(
                "Your credentials for {context} are not allowed to get it. This is an RBAC refusal, not an empty object."
            ),
        ),
        QueryErrorKind::AuthExpired => (
            CardTone::Bad,
            format!("Sign in to {context} again"),
            "The app keeps no cached view of this cluster, so there is nothing to show instead."
                .to_owned(),
        ),
        QueryErrorKind::ConnectionFailed => (
            CardTone::Bad,
            format!("Cannot reach {context}"),
            "Nothing is shown, because none of it would be current.".to_owned(),
        ),
        QueryErrorKind::NotServed => (
            CardTone::Bad,
            "This cluster does not serve this kind".to_owned(),
            "The API group is not available, which is not the same as having none.".to_owned(),
        ),
        QueryErrorKind::BadKubeconfig => (
            CardTone::Bad,
            format!("The kubeconfig entry for {context} cannot be used"),
            "Fix the entry, then open the context again.".to_owned(),
        ),
        QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => (
            CardTone::Bad,
            "Could not read this object".to_owned(),
            "Nothing is shown, because none of it would be current.".to_owned(),
        ),
    };
    let line = if error.message.is_empty() {
        tail
    } else {
        format!("{} {tail}", error.message)
    };
    card(ui, theme, tone, &title, &line);
}

/// The object is not in the latest list: deleted, or the list changed. Said plainly.
fn gone(ui: &mut Ui, theme: &Theme, key: &RowKey) {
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
                    "The latest list does not have it: it was deleted from the cluster. \
                     Nothing is shown from before.",
                )
                .color(p.ink_3),
            )
            .wrap(),
        );
    });
}

/// The facts, and the sections the whole object's do not repeat.
fn value(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    detail: &KindDetail,
    details: &object_details::Read,
    event: &mut Option<Event>,
) {
    facts(ui, ctx, detail);
    for part in detail.sections.iter().filter(|s| !details.has(&s.title)) {
        section(ui, &ctx.theme, |ui| {
            heading(ui, &ctx.theme, &part.title);
            section_body(ui, ctx, part, event);
        });
    }
}

/// `dl.facts`: label and value pairs, the value as the widget of its cell.
fn facts(ui: &mut Ui, ctx: &ContentCtx<'_>, detail: &KindDetail) {
    let p = ctx.theme.palette;
    section(ui, &ctx.theme, |ui| {
        Grid::new("kind-facts")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .min_col_width(object_details::key_width(ui))
            .show(ui, |ui| {
                for (label, value) in &detail.facts {
                    ui.label(RichText::new(label).color(p.ink_3));
                    cell::draw_full(ui, &p, ctx.view.now, value);
                    ui.end_row();
                }
            });
    });
}

fn section_body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    part: &DetailSection,
    event: &mut Option<Event>,
) {
    let p = ctx.theme.palette;
    match &part.body {
        SectionBody::Rows { columns, rows } => rows_table(ui, ctx, &part.title, columns, rows),
        SectionBody::Links(links) => {
            ui.spacing_mut().item_spacing.y = 4.0;
            for link in links {
                link_row(ui, ctx, link, event);
            }
        }
        SectionBody::Pills(pills) => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (tone, text) in pills {
                    pill(ui, &p, super::words::pill_tone(*tone), text);
                }
            });
        }
        SectionBody::Note(text) => {
            ui.add(egui::Label::new(RichText::new(text).color(p.ink_2)).wrap());
        }
    }
}

/// A small table: the column names in `ink-3`, then one line per row.
fn rows_table(ui: &mut Ui, ctx: &ContentCtx<'_>, id: &str, columns: &[String], rows: &[Vec<Cell>]) {
    let p = ctx.theme.palette;
    Grid::new(("kind-section", id))
        .num_columns(columns.len().max(1))
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for column in columns {
                ui.label(RichText::new(column).size(12.0).color(p.ink_3));
            }
            ui.end_row();
            for row in rows {
                for value in row {
                    cell::draw_full(ui, &p, ctx.view.now, value);
                }
                ui.end_row();
            }
        });
}

/// The colour of a link's status dot.
fn dot(p: &Palette, tone: Tone) -> egui::Color32 {
    match tone {
        Tone::Ok => p.ok,
        Tone::Warn => p.warn,
        Tone::Bad => p.bad,
        Tone::Idle => p.ink_3,
    }
}

/// One link: a status dot when it has a tone, then the label as a link when its object has
/// somewhere to go, as plain text when it has not.
fn link_row(ui: &mut Ui, ctx: &ContentCtx<'_>, link: &ObjectLink, event: &mut Option<Event>) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(tone) = link.tone {
            let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 4.0, dot(&p, tone));
        }
        match link_for_object(&link.target) {
            Some(target) => {
                if target_link(ui, &ctx.theme, &link.label, &target) {
                    *event = Some(Event::Open(target));
                }
            }
            None => text_cell(ui, RichText::new(&link.label).color(p.ink)),
        }
        // The backend's word about the object (an address, an expiry), muted, after the label.
        if let Some(detail) = &link.detail {
            text_cell(ui, RichText::new(detail).color(p.ink_3));
        }
    });
}
