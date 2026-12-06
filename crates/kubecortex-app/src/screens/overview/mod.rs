//! The Overview screen (`SCREENS.overview` in `design/mock/index.html`): four stat cards (nodes
//! ready, pods running, deployments available, control plane), Needs attention, Capacity,
//! Objects by kind and Recent warnings.
//!
//! - Every figure is `Api::overview`'s (rule C5). The screen maps values to widgets: it counts
//!   nothing and picks no tone. The one figure it works out is the ring's display-only percent
//!   from the engine's sums ([`words::percent`]).
//! - Before the first answer every card says "Loading", never 0 (rule A1). A count that is
//!   forbidden, failed or partial says so in words, per card and per row.
//! - Capacity is a snapshot of node metrics with its time (rule A2), names the nodes left out
//!   of the totals, and with no metrics server shows "No usage figures" instead of rings at 0%.
//! - A click on a row of Objects by kind opens that kind's list; problems and warnings link to
//!   their objects where the app can go there. Clicks become [`Request::Open`] for the app.
//! - The page scrolls as a whole; its tables are at most nine rows, so they are not virtualised.

mod capacity;
mod cards;
mod layout;
mod panels;
mod words;

#[cfg(test)]
mod rig;
#[cfg(test)]
mod tests;

use super::states;
use super::{Feeds, Request, context_name};
use crate::screens::events::Target;
use crate::shell::{ContentCtx, NavItem};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui};
use kubecortex_core::{NodeUsage, Overview, QueryResult};

/// Draws the Overview's body: the freshness line, then the page or the state the result is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    ctx.freshness_line(
        ui,
        feeds.overview,
        "pods, nodes, deployments and events",
        feeds.pods.started,
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let zone = ctx.view.zone;
    match feeds.overview {
        Some(QueryResult::Unsupported { reason }) => {
            states::unsupported(ui, &theme, "the overview", reason);
        }
        Some(QueryResult::Error(error)) => {
            states::failed(ui, &theme, "the overview", context_name(ctx), error);
        }
        Some(QueryResult::Value(_)) | None => {
            let result = panels::partial_of(feeds.overview);
            ScrollArea::vertical()
                .id_salt("overview-page")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    page(ui, &theme, zone, result, feeds.metrics, out);
                });
        }
    }
}

/// The notice and the two grids of cards.
fn page(
    ui: &mut Ui,
    theme: &Theme,
    zone: crate::shell::ClockZone,
    result: Option<(&Overview, bool)>,
    metrics: Option<&QueryResult<Vec<NodeUsage>>>,
    out: &mut Vec<Request>,
) {
    let overview = result.map(|(o, _)| o);
    metrics_notice(ui, theme, metrics);
    let (tile_weights, panel_weights) = layout::weights(ui.available_width());
    layout::grid(
        ui,
        "overview-stats",
        (layout::TILE_GAP, tile_weights),
        4,
        |ui, i, width, height| {
            cards::draw(ui, theme, overview, i, (width, height));
        },
    );
    layout::grid(
        ui,
        "overview-panels",
        (layout::GAP, panel_weights),
        4,
        |ui, i, width, height| {
            let size = (width, height);
            match i {
                0 => {
                    let all = layout::panel(
                        ui,
                        theme,
                        size,
                        (
                            theme::icons::WARNING,
                            "Needs attention",
                            Some(("All problems", NavItem::Problems)),
                        ),
                        |ui| panels::attention(ui, theme, result, out),
                    );
                    if all {
                        out.push(Request::Open(Target::Screen(NavItem::Problems)));
                    }
                }
                1 => {
                    layout::panel(
                        ui,
                        theme,
                        size,
                        (theme::icons::GAUGE, "Capacity", None),
                        |ui| capacity::body(ui, theme, zone, overview, metrics),
                    );
                }
                2 => {
                    layout::panel(
                        ui,
                        theme,
                        size,
                        (theme::icons::STACK_SIMPLE, "Objects by kind", None),
                        |ui| panels::by_kind(ui, theme, overview, out),
                    );
                }
                _ => {
                    let all = layout::panel(
                        ui,
                        theme,
                        size,
                        (
                            theme::icons::BELL,
                            "Recent warnings",
                            Some(("Events", NavItem::Events)),
                        ),
                        |ui| panels::warnings(ui, theme, zone, result, out),
                    );
                    if all {
                        out.push(Request::Open(Target::Screen(NavItem::Events)));
                    }
                }
            }
        },
    );
}

/// The banner above the cards when node metrics are not available (`metricsNotice` in the mock):
/// the cluster has no metrics server, or the backend gave another reason. A read that failed is
/// said in the Capacity panel.
fn metrics_notice(ui: &mut Ui, theme: &Theme, metrics: Option<&QueryResult<Vec<NodeUsage>>>) {
    let Some(QueryResult::Unsupported { reason }) = metrics else {
        return;
    };
    let p = &theme.palette;
    let (title, body) = if reason.as_str() == capacity::NO_METRICS {
        (
            "No metrics server in this cluster".to_owned(),
            "The metrics API (metrics.k8s.io) is not served, so CPU and memory use cannot be \
             shown. This is not zero usage."
                .to_owned(),
        )
    } else {
        (
            "Node metrics are not available".to_owned(),
            format!("{reason}. CPU and memory use cannot be shown. This is not zero usage."),
        )
    };
    Frame::new()
        .fill(p.info_soft)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(
                    RichText::new(egui_phosphor::regular::INFO)
                        .size(18.0)
                        .color(p.info),
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(title)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                    ui.label(RichText::new(body).color(p.ink));
                });
            });
        });
    ui.add_space(14.0);
}
