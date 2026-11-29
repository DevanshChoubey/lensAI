//! The Topology screen (`SCREENS.topology` in `design/mock/index.html`): Ingresses, Services,
//! workloads and external hosts in layered columns, with an edge for each reason the engine found
//! and a side panel that says why. Edges are not traffic.
//!
//! - Everything drawn is a [`TopologyOutcome`] made by `lens-api` (rule C5): the node cards, their
//!   tones, the edge styles and sentences, the layer and row of each node, what the cap hid and
//!   which kinds could not be read. The screen scales integer cells to points and decides nothing
//!   about the cluster (rule A8).
//! - Each state is its own: connecting (no result yet, or kinds not yet answered: the engine names
//!   them), the inputs watch refused or failed, no
//!   workloads (every kind was listed), no access (every workload kind refused, never "no
//!   workloads"), not supported, a partial graph (dashed boxes where a kind should be, with the
//!   banner), and a capped one (what was hidden, by kind).
//! - A node is selected by clicking its card. The selection is a [`NodeId`]; one that is no longer
//!   in the graph shows the hint, not a stale panel.
//! - "Choose namespaces" (empty state, cap banner) opens the scope chip's list through
//!   `shell::open_picker`; the screen owns no scope (rule D4).
//! - Left out, not faked: the mock's "Copy the refusal" button (the refusal carries no server
//!   text) and a link to Logs (Logs opens from a pod, not from a screen). The words point at the
//!   scope chip instead.
//! - The mock's "+ N more objects" box is a placeholder node the engine places (layer 0, under
//!   the first node, as the mock puts it under the Ingress), drawn like any other node; the cap
//!   banner carries the per-kind counts.

mod canvas;
mod geometry;
mod notices;
mod panel;
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod tests;
mod words;

use super::states::{self, Body};
use super::{Feeds, Request, context_name};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Frame, Margin, RichText, ScrollArea, Stroke, Ui, UiBuilder, pos2};
use lens_core::{NamespaceScope, NodeId, TopologyOutcome, TopologyView};

/// What the Topology screen remembers between frames: the selected node.
#[derive(Debug, Clone, Default)]
pub struct State {
    selected: Option<NodeId>,
}

impl State {
    /// Selects the node, as a click on its card does.
    pub fn select(&mut self, node: NodeId) {
        self.selected = Some(node);
    }

    /// The selected node, if any.
    pub fn selected(&self) -> Option<&NodeId> {
        self.selected.as_ref()
    }
}

/// Where the side panel sits at its narrowest: below this the panel goes under the graph (the
/// mock stacks the panes under 1240 px).
const NARROWEST_SPLIT: f32 = 760.0;
/// The side panel's width (`.split.topo-split` in the mock).
const PANEL_WIDTH: f32 = 320.0;

/// What the draw entry needs besides the outcome.
pub(crate) struct Inputs<'a> {
    /// The active theme.
    pub(crate) theme: &'a Theme,
    /// The open context's name, for the words of a state.
    pub(crate) context: &'a str,
    /// The namespace scope.
    pub(crate) scope: &'a NamespaceScope,
}

/// Draws the Topology body in the app: the freshness line, then the graph or the state the feed
/// is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let context = context_name(ctx).to_owned();
    let scope = ctx.view.scope.clone();
    let inputs = Inputs {
        theme: &theme,
        context: &context,
        scope: &scope,
    };
    let Some(feed) = feeds.topology.as_ref() else {
        states::connecting(ui, &theme, "topology", &context);
        return;
    };
    let what = match feed.outcome {
        Some(TopologyOutcome::View(view)) => format!("the topology: {}", words::summary(view)),
        Some(TopologyOutcome::NoWorkloads) => {
            format!("workloads in {}: none found", words::scope_phrase(&scope))
        }
        Some(
            TopologyOutcome::Connecting { .. }
            | TopologyOutcome::NoAccess { .. }
            | TopologyOutcome::Unsupported { .. },
        )
        | None => "the topology".to_owned(),
    };
    // While kinds are still connecting the watch holds a value (the names it waits for), but
    // nothing is current: the line says "Connecting for ..." as for a watch with no answer.
    let connecting = matches!(feed.outcome, Some(TopologyOutcome::Connecting { .. }));
    let result = if connecting { None } else { feed.feed.result };
    ctx.named_list_freshness_line(ui, result, &what, feed.feed.started);
    ui.add_space(12.0);
    if let Some(outcome) = feed.outcome {
        draw(ui, &inputs, state, outcome, out);
        return;
    }
    match states::classify(feed.feed.result) {
        Body::Forbidden(error) => {
            states::forbidden(
                ui,
                &theme,
                "topology inputs",
                &context,
                &words::scope_phrase(&scope),
                error,
            );
        }
        Body::Failed(error) => states::failed(ui, &theme, "topology inputs", &context, error),
        Body::Unsupported(reason) => notices::unsupported(ui, &theme, reason),
        Body::Connecting | Body::Rows { .. } => {
            states::connecting(ui, &theme, "topology", &context);
        }
    }
}

/// Draws one outcome: the graph with its panel, or the state that replaces it. Clicks that leave
/// the screen are pushed to `out`.
pub(crate) fn draw(
    ui: &mut Ui,
    inputs: &Inputs<'_>,
    state: &mut State,
    outcome: &TopologyOutcome,
    out: &mut Vec<Request>,
) {
    match outcome {
        TopologyOutcome::Connecting { waiting } => {
            notices::connecting(ui, inputs.theme, inputs.context, waiting);
        }
        TopologyOutcome::View(view) => split(ui, inputs, state, view, out),
        TopologyOutcome::NoWorkloads => notices::no_workloads(ui, inputs.theme, inputs.scope, out),
        TopologyOutcome::NoAccess { kinds } => {
            notices::no_access(ui, inputs.theme, inputs.context, inputs.scope, kinds);
        }
        TopologyOutcome::Unsupported { reason } => notices::unsupported(ui, inputs.theme, reason),
    }
}

/// Draws one outcome the way the app does, for the `topology` example, which has no `App` to put
/// a hand-built view into (the engine is a later task). Links that would leave the screen do
/// nothing.
pub fn preview(
    ui: &mut Ui,
    theme: &Theme,
    context: &str,
    scope: &NamespaceScope,
    state: &mut State,
    outcome: &TopologyOutcome,
) {
    let inputs = Inputs {
        theme,
        context,
        scope,
    };
    if let TopologyOutcome::View(view) = outcome {
        let p = theme.palette;
        ui.label(RichText::new(words::summary(view)).color(p.ink_3));
        ui.add_space(12.0);
    }
    draw(ui, &inputs, state, outcome, &mut Vec::new());
}

/// The graph on the left and the panel on the right, or stacked when the pane is narrow.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn split(
    ui: &mut Ui,
    inputs: &Inputs<'_>,
    state: &mut State,
    view: &TopologyView,
    out: &mut Vec<Request>,
) {
    let full = ui.available_rect_before_wrap();
    let p = inputs.theme.palette;
    let (main, side) = if full.width() < NARROWEST_SPLIT {
        let cut = full.top() + full.height() * 0.6;
        (
            egui::Rect::from_min_max(full.min, pos2(full.right(), cut)),
            egui::Rect::from_min_max(pos2(full.left(), cut), full.max),
        )
    } else {
        let cut = full.right() - PANEL_WIDTH;
        (
            egui::Rect::from_min_max(full.min, pos2(cut, full.bottom())),
            egui::Rect::from_min_max(pos2(cut, full.top()), full.max),
        )
    };
    ui.scope_builder(UiBuilder::new().max_rect(main), |ui| {
        if let Some(clicked) = graph_pane(ui, inputs, state.selected.as_ref(), view, out) {
            state.selected = Some(clicked);
        }
    });
    ui.painter().rect_filled(side, 0.0, p.sheet);
    if full.width() < NARROWEST_SPLIT {
        ui.painter()
            .hline(side.x_range(), side.top(), Stroke::new(1.0, p.line));
    } else {
        ui.painter()
            .vline(side.left(), side.y_range(), Stroke::new(1.0, p.line));
    }
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
        let node = state
            .selected
            .as_ref()
            .and_then(|id| view.graph.nodes.iter().find(|n| &n.id == id));
        panel::show(ui, inputs.theme, view, node, out);
    });
    ui.advance_cursor_after_rect(full);
}

/// The banners, the canvas and the legend. Returns the node clicked this frame.
fn graph_pane(
    ui: &mut Ui,
    inputs: &Inputs<'_>,
    selected: Option<&NodeId>,
    view: &TopologyView,
    out: &mut Vec<Request>,
) -> Option<NodeId> {
    let theme = inputs.theme;
    let mut clicked = None;
    ScrollArea::vertical()
        .id_salt("topology-canvas")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            padded(ui, |ui| {
                notices::partial(ui, theme, &view.graph.missing, inputs.scope);
                if let Some(cap) = &view.graph.cap {
                    notices::capped(ui, theme, cap, out);
                }
            });
            let found = canvas_block(ui, theme, view, selected);
            clicked = found.clicked;
            padded(ui, |ui| legend(ui, theme, view, found.skipped));
            ui.add_space(12.0);
        });
    clicked
}

/// The mock's side margin of the banners and the legend (`margin: 12px 16px 0`); the canvas runs
/// to the pane's edges.
fn padded(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

/// Allocates the canvas at the scale that fits the pane and paints the view in it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn canvas_block(
    ui: &mut Ui,
    theme: &Theme,
    view: &TopologyView,
    selected: Option<&NodeId>,
) -> canvas::Outcome {
    let extent = geometry::extent(view.layout.layers, view.layout.rows);
    // The mock's drawing has no margin on the right; leave one so the last card clears the panel.
    let width = ui.available_width() - 16.0;
    // Narrower than the smallest scale: the canvas scrolls sideways.
    ScrollArea::horizontal()
        .id_salt("topology-canvas-x")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let scale = geometry::Scale::fit(extent, width, ui.cursor().min);
            let rect = ui.allocate_space(scale.size(extent)).1;
            let scale = geometry::Scale {
                origin: rect.min,
                ..scale
            };
            canvas::paint(ui, theme, view, scale, selected)
        })
        .inner
}

/// The legend under the canvas, the resource-backend count when there is one, and anything the
/// layout had no place for.
fn legend(ui: &mut Ui, theme: &Theme, view: &TopologyView, skipped: canvas::Skipped) {
    let p = theme.palette;
    ui.add_space(6.0);
    let mut note = |text: String| {
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.ink_3)).wrap());
    };
    note("Red: leads to something not fully ready. Amber: partly ready. Dashed: outside the cluster or not readable; reachability is not checked.".to_owned());
    if view.graph.resource_backends > 0 {
        let (noun, verb) = if view.graph.resource_backends == 1 {
            ("rule", "sends")
        } else {
            ("rules", "send")
        };
        note(format!(
            "{} Ingress {noun} {verb} to a resource backend, which is not drawn.",
            view.graph.resource_backends
        ));
    }
    if skipped.nodes > 0 || skipped.edges > 0 {
        note(format!(
            "The layout has no place for {} objects and {} links, so they are not drawn.",
            skipped.nodes, skipped.edges
        ));
    }
}
