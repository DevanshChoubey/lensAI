//! The painter: node cards and edges drawn from a [`TopologyView`] (`topoSvg` in
//! `design/mock/index.html`). Positions come from the layout; tones, dashes and edge styles come
//! from the engine's own fields. Nothing is worked out here (rule C5).
//!
//! Painted text is not in egui's accessibility tree, so each card is also an interactive widget
//! with a label that says what it is, which a test or a screen reader can find.

use super::geometry::{self, Scale};
use crate::theme::{self, Palette, Theme};
use egui::epaint::PathStroke;
use egui::text::LayoutJob;
use egui::{
    Color32, CornerRadius, FontId, Rect, Sense, Shape, Stroke, StrokeKind, TextFormat, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use kubecortex_core::{
    EdgeStyle, NodeId, NodeKind, Tone, TopologyEdge, TopologyNode, TopologyView,
};
use std::collections::BTreeMap;

/// What the canvas found it could not draw.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Skipped {
    /// Nodes with no cell in the layout.
    pub(super) nodes: u32,
    /// Edges with an end that is not drawn.
    pub(super) edges: u32,
}

/// What a frame of the canvas did.
#[derive(Debug, Default)]
pub(super) struct Outcome {
    /// The node the user clicked.
    pub(super) clicked: Option<NodeId>,
    /// What was left out because the layout had no place for it.
    pub(super) skipped: Skipped,
}

/// The accessible label of a card: kind, name, namespace, port and readiness.
pub(super) fn node_label(node: &TopologyNode) -> String {
    if let Some(lines) = &node.lines {
        return format!("{} {}", lines.first, lines.second);
    }
    let ns = node
        .namespace
        .as_ref()
        .map_or_else(String::new, |n| format!(" in {n}"));
    let port = node
        .port
        .map_or_else(String::new, |p| format!(", port {p}"));
    format!(
        "{} {}{ns}{port}, {}",
        node.kind.label(),
        node.name,
        node.readiness.label()
    )
}

/// Draws the nodes and edges of `view` into the space the caller made at `scale`.
pub(super) fn paint(
    ui: &mut Ui,
    theme: &Theme,
    view: &TopologyView,
    scale: Scale,
    selected: Option<&NodeId>,
) -> Outcome {
    let mut out = Outcome::default();
    let mut rects: BTreeMap<&NodeId, Rect> = BTreeMap::new();
    for node in &view.graph.nodes {
        match view.placed(&node.id) {
            Some(cell) => {
                rects.insert(&node.id, scale.node(cell.layer, cell.row));
            }
            None => out.skipped.nodes += 1,
        }
    }
    for edge in &view.graph.edges {
        match (rects.get(&edge.from), rects.get(&edge.to)) {
            (Some(from), Some(to)) => paint_edge(ui, &theme.palette, scale, edge, *from, *to),
            (Some(_) | None, _) => out.skipped.edges += 1,
        }
    }
    for node in &view.graph.nodes {
        let Some(rect) = rects.get(&node.id) else {
            continue;
        };
        let is_selected = selected == Some(&node.id);
        if card(ui, theme, scale, node, *rect, is_selected) {
            out.clicked = Some(node.id.clone());
        }
    }
    out
}

/// One edge: the curve in the style the engine chose, and an arrowhead.
fn paint_edge(ui: &Ui, p: &Palette, scale: Scale, edge: &TopologyEdge, from: Rect, to: Rect) {
    let (color, dash) = match edge.style {
        EdgeStyle::Plain => (p.ink_3, None),
        EdgeStyle::Bad => (p.bad, Some((6.0, 4.0))),
        EdgeStyle::Dotted => (p.ink_3, Some((2.0, 4.0))),
    };
    let stroke = Stroke::new(scale.len(1.4).max(1.0), color);
    let ctrl = geometry::edge_points(scale, from, to);
    let points = geometry::sample(ctrl);
    let painter = ui.painter();
    match dash {
        None => {
            painter.add(Shape::line(points, stroke));
        }
        Some((dash, gap)) => {
            painter.extend(Shape::dashed_line(
                &points,
                stroke,
                scale.len(dash),
                scale.len(gap),
            ));
        }
    }
    arrowhead(painter, ctrl[3], ctrl[3] - ctrl[2], color, scale.len(9.0));
}

/// A filled triangle whose tip is at `tip`, pointing along `dir`.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
fn arrowhead(painter: &egui::Painter, tip: egui::Pos2, dir: egui::Vec2, color: Color32, size: f32) {
    let dir = dir.normalized();
    if !dir.x.is_finite() || !dir.y.is_finite() {
        return;
    }
    let normal = vec2(-dir.y, dir.x);
    let base = tip - dir * size;
    painter.add(Shape::convex_polygon(
        vec![
            tip,
            base + normal * (size * 0.5),
            base - normal * (size * 0.5),
        ],
        color,
        PathStroke::NONE,
    ));
}

/// The border of a card: the engine's tone, then the selection, as the mock's `.node` rules.
pub(super) fn border(p: &Palette, tone: Tone, selected: bool) -> (Color32, f32) {
    if selected {
        return (p.accent, 2.2);
    }
    match tone {
        Tone::Bad => (p.bad, 1.8),
        Tone::Warn => (p.warn, 1.8),
        Tone::Ok | Tone::Idle => (p.line_2, 1.2),
    }
}

/// One node card. True when it was clicked.
fn card(
    ui: &mut Ui,
    theme: &Theme,
    scale: Scale,
    node: &TopologyNode,
    rect: Rect,
    selected: bool,
) -> bool {
    let p = &theme.palette;
    let response = ui.interact(
        rect,
        ui.id().with(("topology-node", &node.id.0)),
        Sense::click(),
    );
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, node_label(node)));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    // The card cuts long names; the full words are on hover.
    let response = response.on_hover_text(node_label(node));
    // Off-screen cards keep their widget (for the accessibility tree) but paint nothing: the
    // middle-ellipsis fit measures text, which is the cost of a large graph.
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let radius = CornerRadius::same(6);
    let (color, width) = border(p, node.tone, selected);
    let stroke = Stroke::new(scale.len(width).max(1.0), color);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, p.sheet);
    if node.kind.is_dashed() {
        dashed_rect(
            painter,
            rect,
            scale.len(6.0),
            stroke,
            scale.len(5.0),
            scale.len(4.0),
        );
    } else {
        painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    }
    text_lines(painter, p, scale, node, rect);
    response.clicked()
}

/// The size of a card's name on screen, whatever the zoom (U16).
pub(super) const NAME_PX: f32 = 11.5;
/// The size of a card's kind line on screen, whatever the zoom (U16).
pub(super) const KIND_PX: f32 = 10.0;

/// A dashed outline of a rounded rectangle.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
pub(super) fn dashed_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    let r = radius;
    let mut path = Vec::new();
    let corners = [
        (rect.left_top() + vec2(r, r), std::f32::consts::PI),
        (rect.right_top() + vec2(-r, r), std::f32::consts::PI * 1.5),
        (rect.right_bottom() + vec2(-r, -r), 0.0),
        (
            rect.left_bottom() + vec2(r, -r),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (centre, start) in corners {
        for i in 0..=4u8 {
            let a = start + std::f32::consts::FRAC_PI_2 * f32::from(i) / 4.0;
            path.push(centre + vec2(a.cos(), a.sin()) * r);
        }
    }
    path.push(path.first().copied().unwrap_or(rect.left_top()));
    painter.extend(Shape::dashed_line(&path, stroke, dash, gap));
}

/// The two lines of a card: `Kind · namespace · port N`, then the name and, for a workload, its
/// ready count (`rd` in the mock) as its own pill at the right, never cut (UXR-O2). A node the
/// engine worded itself (a placeholder) draws its two lines as given. Names are cut in the middle
/// so the end that tells nodes apart stays; the card's tooltip has them whole.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
fn text_lines(painter: &egui::Painter, p: &Palette, scale: Scale, node: &TopologyNode, rect: Rect) {
    let inset = scale.len(10.0);
    let width = rect.width() - 2.0 * inset;
    let ns = node
        .namespace
        .as_ref()
        .map_or_else(String::new, |n| format!(" \u{b7} {n}"));
    let port = node
        .port
        .map_or_else(String::new, |p| format!(" \u{b7} port {p}"));
    // Text is the same size on screen whatever the zoom (U16): names at 11.5 px, kinds at 10 px.
    let small = FontId::proportional(KIND_PX);
    let bold = theme::semibold_font(NAME_PX);
    let (kind, name, ready) = node.lines.as_ref().map_or_else(
        || {
            let (name, ready) = name_and_ready(painter, node, &bold, width);
            (format!("{}{ns}{port}", node.kind.label()), name, ready)
        },
        |lines| (lines.first.clone(), lines.second.clone(), None),
    );
    let kind = crate::shell::mid_fit(painter, &kind, &small, width);
    one_line(
        painter,
        &kind,
        small.clone(),
        p.ink_3,
        pos2(rect.left() + inset, rect.top() + scale.len(8.0)),
        width,
    );
    let name_at = pos2(rect.left() + inset, rect.top() + scale.len(30.0));
    one_line(painter, &name, bold, p.ink, name_at, width);
    if let Some(ready) = ready {
        let tone = match node.tone {
            Tone::Bad => p.bad,
            Tone::Warn => p.warn,
            Tone::Ok => p.ok,
            Tone::Idle => p.ink_3,
        };
        let galley = painter.layout_no_wrap(ready, small, tone);
        let size = galley.size() + vec2(10.0, 4.0);
        let pill = Rect::from_min_size(pos2(rect.right() - inset - size.x, name_at.y - 1.0), size);
        painter.rect_filled(pill, CornerRadius::same(255), tone.gamma_multiply(0.14));
        painter.galley(pill.center() - galley.size() / 2.0, galley, tone);
    }
}

/// The name a card draws, cut in the middle to the width left beside the ready pill, and the
/// pill's words (`None` when the kind carries no count). The count is never cut (UXR-O2).
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
pub(super) fn name_and_ready(
    painter: &egui::Painter,
    node: &TopologyNode,
    font: &FontId,
    width: f32,
) -> (String, Option<String>) {
    let ready = ready_short(node);
    let pill = ready.as_ref().map_or(0.0, |r| {
        painter
            .layout_no_wrap(r.clone(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x
            + 18.0
    });
    let name = crate::shell::mid_fit(painter, &node.name, font, (width - pill).max(0.0));
    (name, ready)
}

/// The ready count a workload's card carries; other kinds carry none (the mock's `rd`).
fn ready_short(node: &TopologyNode) -> Option<String> {
    match node.kind {
        NodeKind::Deployment | NodeKind::StatefulSet | NodeKind::DaemonSet => {
            node.readiness.short()
        }
        NodeKind::Ingress
        | NodeKind::Service
        | NodeKind::ExternalHost
        | NodeKind::OutOfScope
        | NodeKind::Placeholder => None,
    }
}

/// One line of text at `at`, cut with an ellipsis at `width`.
fn one_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    at: egui::Pos2,
    width: f32,
) {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = painter.layout_job(job);
    painter.galley(at, galley, color);
}
