//! The Topology screen (`SCREENS.topology` in `design/mock/index.html`): Ingresses, Services,
//! workloads and external hosts in layered columns, with an edge for each reason the engine found
//! and a side panel that says why. Edges are not traffic.
//!
//! - Everything drawn is a [`TopologyOutcome`] made by `kubecortex-api` (rule C5): the node cards, their
//!   tones, the edge styles and sentences, the layer and row of each node, what the cap hid and
//!   which kinds could not be read. The screen scales integer cells to points and decides nothing
//!   about the cluster (rule A8).
//! - Each state is its own: connecting (no result yet, or kinds not yet answered: the engine names
//!   them), the inputs watch refused or failed, no
//!   workloads (every kind was listed), no access (every workload kind refused, never "no
//!   workloads"), not supported, a partial graph (dashed boxes where a kind should be, with the
//!   banner), and a capped one (what was hidden, by kind).
//! - A node is selected by clicking its card. The selection is a [`NodeId`]; the details panel is
//!   there only while it names a node in the graph, with Close and Esc (UXR-P1). Otherwise the
//!   canvas takes the pane and a line over it says how to select.
//! - The canvas pans (drag, wheel) and zooms (Ctrl+wheel, the controls, Ctrl+= Ctrl+- Ctrl+0),
//!   as a percentage of the scale that fits the pane (UXR-O1).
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
#[cfg(test)]
mod tests_ux;
mod words;

use super::states::{self, Body};
use super::{Feeds, Request, context_name};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Frame, Margin, RichText, ScrollArea, Stroke, Ui, UiBuilder, pos2};
use kubecortex_core::{NamespaceScope, NodeId, QueryResult, TopologyOutcome, TopologyView};

/// The canvas zoom (UXR-O1, U17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    /// The graph fits the pane, never above 100% (the screen opens here).
    Fit,
    /// A fixed scale in percent of the drawing's own size (100 is the drawing as designed).
    Percent(u16),
}

/// What the Topology screen remembers between frames: the selected node and the zoom.
#[derive(Debug, Clone)]
pub struct State {
    selected: Option<NodeId>,
    zoom: Zoom,
}

impl Default for State {
    fn default() -> Self {
        Self {
            selected: None,
            zoom: Zoom::Fit,
        }
    }
}

/// The scale zooming starts from when it leaves Fit (U17: "zooming leaves Fit and starts at
/// 100%").
const START: u16 = 100;
/// One zoom step (the mock's `data-k="25"`).
const ZOOM_STEP: u16 = 25;
/// The zoom limits.
const ZOOM_RANGE: (u16, u16) = (25, 400);

impl State {
    /// Selects the node, as a click on its card does.
    pub fn select(&mut self, node: NodeId) {
        self.selected = Some(node);
    }

    /// The selected node, if any.
    pub fn selected(&self) -> Option<&NodeId> {
        self.selected.as_ref()
    }

    /// The canvas zoom: Fit, or a fixed percentage.
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Zooms one step in (`true`) or out, within the limits. Leaving Fit starts from 100%.
    fn step_zoom(&mut self, zoom_in: bool) {
        let from = match self.zoom {
            Zoom::Fit => START,
            Zoom::Percent(percent) => percent,
        };
        let next = if zoom_in {
            from.saturating_add(ZOOM_STEP)
        } else {
            from.saturating_sub(ZOOM_STEP)
        };
        self.zoom = Zoom::Percent(next.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1));
    }

    /// Takes this frame's zoom keys and Esc (which closes the details).
    fn keys(&mut self, ui: &Ui) {
        use crate::keymap::{Action, Scope, UxAction};
        for action in crate::keymap::take(ui.ctx(), &[Scope::Topology]) {
            // `Scope::Topology` holds only the zoom keys; anything else is not this screen's.
            let Action::Ux(key) = action else {
                continue;
            };
            match key {
                UxAction::ZoomIn => self.step_zoom(true),
                UxAction::ZoomOut => self.step_zoom(false),
                UxAction::ZoomFit => self.zoom = Zoom::Fit,
                UxAction::ContextSwitcher | UxAction::Refresh => {}
            }
        }
        if self.selected.is_some()
            && !crate::keymap::modal_open(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.selected = None;
        }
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
    /// When the topology was asked for, for the loading label's "N s".
    pub(crate) since: Option<std::time::SystemTime>,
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
    // What the words below are about: the namespaces that answered.
    let read = feeds.topology.as_ref().and_then(|t| t.feed.result);
    let scope = match read {
        Some(QueryResult::Value(snapshot)) => snapshot.scope.answered_of(ctx.view.scope),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => {
            ctx.view.scope.clone()
        }
    };
    let inputs = Inputs {
        theme: &theme,
        context: &context,
        scope: &scope,
        since: feeds.topology.as_ref().and_then(|t| t.feed.started),
    };
    let Some(feed) = feeds.topology.as_ref() else {
        notices::connecting(ui, &theme, &context, (&[], None));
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
        Body::Forbidden(error) if ctx.view.scope.names().len() > 1 => {
            states::refused(ui, ctx, "topology inputs", error);
        }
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
            notices::connecting(ui, &theme, &context, (&[], inputs.since));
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
            notices::connecting(ui, inputs.theme, inputs.context, (waiting, inputs.since));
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
        since: None,
    };
    if let TopologyOutcome::View(view) = outcome {
        let p = theme.palette;
        ui.label(RichText::new(words::summary(view)).color(p.ink_3));
        ui.add_space(12.0);
    }
    draw(ui, &inputs, state, outcome, &mut Vec::new());
}

/// The graph, and the details panel on the right (or under it when the pane is narrow) while a
/// node is selected (UXR-P1). With nothing selected the graph takes the whole pane.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn split(
    ui: &mut Ui,
    inputs: &Inputs<'_>,
    state: &mut State,
    view: &TopologyView,
    out: &mut Vec<Request>,
) {
    state.keys(ui);
    let full = ui.available_rect_before_wrap();
    let p = inputs.theme.palette;
    let node = state
        .selected
        .as_ref()
        .and_then(|id| view.graph.nodes.iter().find(|n| &n.id == id));
    let narrow = full.width() < NARROWEST_SPLIT;
    let (main, side) = match node {
        None => (full, None),
        Some(_) if narrow => {
            let cut = full.top() + full.height() * 0.6;
            (
                egui::Rect::from_min_max(full.min, pos2(full.right(), cut)),
                Some(egui::Rect::from_min_max(pos2(full.left(), cut), full.max)),
            )
        }
        Some(_) => {
            let cut = full.right() - PANEL_WIDTH;
            (
                egui::Rect::from_min_max(full.min, pos2(cut, full.bottom())),
                Some(egui::Rect::from_min_max(pos2(cut, full.top()), full.max)),
            )
        }
    };
    ui.scope_builder(UiBuilder::new().max_rect(main), |ui| {
        if let Some(clicked) = graph_pane(ui, inputs, state, node.is_none(), view, out) {
            state.selected = Some(clicked);
        }
    });
    if let (Some(side), Some(node)) = (side, node) {
        ui.painter().rect_filled(side, 0.0, p.sheet);
        if narrow {
            ui.painter()
                .hline(side.x_range(), side.top(), Stroke::new(1.0, p.line));
        } else {
            ui.painter()
                .vline(side.left(), side.y_range(), Stroke::new(1.0, p.line));
        }
        let closed = ui
            .scope_builder(UiBuilder::new().max_rect(side), |ui| {
                panel::show(ui, inputs.theme, view, node, out)
            })
            .inner;
        if closed {
            state.selected = None;
        }
    }
    ui.advance_cursor_after_rect(full);
}

/// The banners, the canvas with its zoom controls, and the legend. Returns the node clicked this
/// frame. `hint` puts the "select a node" words over the canvas when no panel is open.
fn graph_pane(
    ui: &mut Ui,
    inputs: &Inputs<'_>,
    state: &mut State,
    hint: bool,
    view: &TopologyView,
    out: &mut Vec<Request>,
) -> Option<NodeId> {
    let theme = inputs.theme;
    padded(ui, |ui| {
        notices::partial(ui, theme, &view.graph.missing, inputs.scope);
        if let Some(cap) = &view.graph.cap {
            notices::capped(ui, theme, cap, out);
        }
        if hint {
            ui.add_space(6.0);
            ui.label(
                RichText::new(panel::HINT)
                    .size(12.0)
                    .color(theme.palette.ink_3),
            );
        }
    });
    let legend_room = 64.0;
    let found = canvas_block(ui, theme, view, state, legend_room);
    padded(ui, |ui| legend(ui, theme, view, found.skipped));
    found.clicked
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

/// The canvas: the view at the zoom times the scale that fits the pane, in a scroll area that
/// pans by dragging and by the wheel (UXR-O1), with the zoom controls at its bottom left.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn canvas_block(
    ui: &mut Ui,
    theme: &Theme,
    view: &TopologyView,
    state: &mut State,
    legend_room: f32,
) -> canvas::Outcome {
    let extent = geometry::extent(view.layout.layers, view.layout.rows);
    // The mock's drawing has no margin on the right; leave one so the last card clears the panel.
    let width = ui.available_width() - 16.0;
    let height = (ui.available_height() - legend_room).max(160.0);
    let fit = geometry::Scale::fit(extent, width, pos2(0.0, 0.0));
    let k = match state.zoom {
        Zoom::Fit => fit.k,
        Zoom::Percent(percent) => f32::from(percent) / 100.0,
    };
    let out = ScrollArea::both()
        .id_salt("topology-canvas")
        .auto_shrink([false, true])
        .max_height(height)
        .show(ui, |ui| {
            let scale = geometry::Scale { k, ..fit };
            let size = scale.size(extent);
            // The drawing sits in the middle when it is narrower than the pane (U17).
            let room = egui::vec2(size.x.max(width), size.y);
            let rect = ui.allocate_space(room).1;
            let scale = geometry::Scale {
                origin: rect.min + egui::vec2(((width - size.x) / 2.0).max(0.0), 0.0),
                ..scale
            };
            canvas::paint(ui, theme, view, scale, state.selected.as_ref())
        });
    let shown = out.inner_rect;
    // Ctrl+wheel (and a pinch) is egui's zoom gesture: one step per frame it moves in.
    if ui.rect_contains_pointer(shown) {
        let delta = ui.input(egui::InputState::zoom_delta);
        if delta > 1.0 {
            state.step_zoom(true);
        } else if delta < 1.0 {
            state.step_zoom(false);
        }
    }
    zoom_controls(ui, theme, state, shown, geometry::percent(fit.k));
    out.inner
}

/// Zoom out, the level (click for 100%), zoom in and Fit, at the canvas's bottom left (the mock's
/// `.topo-zoom`). At Fit the level says the scale Fit chose, "Fit · 76%" (`fit_percent`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn zoom_controls(
    ui: &mut Ui,
    theme: &Theme,
    state: &mut State,
    canvas: egui::Rect,
    fit_percent: u16,
) {
    let p = &theme.palette;
    let at = egui::Rect::from_min_size(
        pos2(canvas.left() + 12.0, canvas.bottom() - 36.0),
        egui::vec2(300.0, 28.0),
    );
    let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(theme.radii.m)
        .inner_margin(Margin::symmetric(4, 2))
        .show(&mut ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let button = |ui: &mut Ui, text: &str, name: &str, tip: &str| {
                    let response = ui
                        .add(egui::Button::new(RichText::new(text).size(12.0)).frame(false))
                        .on_hover_text(tip);
                    let name = name.to_owned();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                    });
                    response.clicked()
                };
                if button(
                    ui,
                    egui_phosphor::regular::MINUS,
                    "Zoom out",
                    "Zoom out (Ctrl+-)",
                ) {
                    state.step_zoom(false);
                }
                let (level, tip) = match state.zoom {
                    Zoom::Fit => (format!("Fit \u{b7} {fit_percent}%"), "Show at 100%"),
                    Zoom::Percent(percent) => (format!("{percent}%"), "Back to 100%"),
                };
                if button(ui, &level, &format!("Zoom level {level}, reset"), tip) {
                    state.zoom = Zoom::Percent(START);
                }
                if button(
                    ui,
                    egui_phosphor::regular::PLUS,
                    "Zoom in",
                    "Zoom in (Ctrl+=)",
                ) {
                    state.step_zoom(true);
                }
                ui.separator();
                let fit = format!("{}  Fit", egui_phosphor::regular::CORNERS_OUT);
                if button(
                    ui,
                    &fit,
                    "Fit",
                    "Fit the graph to the panel, never above 100% (Ctrl+0)",
                ) {
                    state.zoom = Zoom::Fit;
                }
            });
        });
}

/// What a legend swatch looks like.
#[derive(Clone, Copy)]
enum Swatch {
    /// A card outline in the colour, solid or dashed.
    Box { bad: bool, warn: bool, dashed: bool },
    /// An edge: red dashed, or grey dotted.
    Edge { red: bool },
}

/// The legend items, in the order they are drawn (the mock's `.tleg19`). Each says what the
/// engine's own tones and edge styles mean; none is a traffic measurement.
const LEGEND: [(Swatch, &str); 5] = [
    (
        Swatch::Box {
            bad: true,
            warn: false,
            dashed: false,
        },
        "Under half ready",
    ),
    (
        Swatch::Box {
            bad: false,
            warn: true,
            dashed: false,
        },
        "Partly ready",
    ),
    (
        Swatch::Box {
            bad: false,
            warn: false,
            dashed: true,
        },
        "Outside the cluster or not readable",
    ),
    (
        Swatch::Edge { red: true },
        "Leads to something not fully ready",
    ),
    (Swatch::Edge { red: false }, "Not checked"),
];

/// One swatch, 18 by 10 points.
fn swatch(ui: &mut Ui, p: &crate::theme::Palette, which: Swatch) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 10.0), egui::Sense::hover());
    let painter = ui.painter();
    match which {
        Swatch::Box { bad, warn, dashed } => {
            let colour = if bad {
                p.bad
            } else if warn {
                p.warn
            } else {
                p.line_2
            };
            let stroke = Stroke::new(1.5, colour);
            if dashed {
                canvas::dashed_rect(painter, rect, 2.0, stroke, 3.0, 2.0);
            } else {
                painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
            }
        }
        Swatch::Edge { red } => {
            let (colour, dash, gap) = if red {
                (p.bad, 4.0, 3.0)
            } else {
                (p.ink_3, 1.0, 3.0)
            };
            let line = [rect.left_center(), rect.right_center()];
            painter.extend(egui::Shape::dashed_line(
                &line,
                Stroke::new(1.5, colour),
                dash,
                gap,
            ));
        }
    }
}

/// The legend under the canvas: a swatch for each colour and line the graph uses, the
/// resource-backend count when there is one, and anything the layout had no place for.
fn legend(ui: &mut Ui, theme: &Theme, view: &TopologyView, skipped: canvas::Skipped) {
    let p = theme.palette;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        for (which, text) in LEGEND {
            swatch(ui, &p, which);
            ui.label(RichText::new(text).size(12.0).color(p.ink_3));
            ui.add_space(10.0);
        }
    });
    let mut note = |text: String| {
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.ink_3)).wrap());
    };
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
