//! Wave 30: the Tree's graph (`w29Graph` in `design/mock/index.html`): the Application, what it
//! declares and what those own, in columns by depth, fixed-size cards and a curve from each
//! parent's right edge to each child's left edge. Sources (when a tool has them) sit in the
//! column left of the root. Pan is the scroll area's; zoom is − level + and Fit (Fit, the
//! default, is the mock's: the drawing scaled to the pane's width, never above 100%).
//!
//! The layout is a pure function of the nodes (tested on its own): a leaf takes the next row,
//! a parent the smallest row of its children, and the column is the depth.

use crate::screens::pill::PillTone;
use crate::shell::ContentCtx;
use egui::{
    Color32, CornerRadius, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use std::collections::BTreeMap;

/// The mock's card width (`W29_NW`).
pub(super) const NODE_W: f32 = 210.0;
/// The mock's card height (`W29_NH`).
pub(super) const NODE_H: f32 = 64.0;
/// The mock's column pitch (`W29_CW`).
pub(super) const COL_W: f32 = 246.0;
/// The mock's row pitch (`W29_RH`).
pub(super) const ROW_H: f32 = 74.0;

/// What a found chip says on hover (the mock's `w29found` title).
pub(super) const FOUND_TIP: &str =
    "Found by KubeCortex AI from the object's own status. Not the controller's verdict.";

/// One card of the graph.
#[derive(Debug, Clone)]
pub(super) struct GraphNode {
    /// Its key (`Kind/namespace/name`, or `app` for the root).
    pub(super) key: String,
    /// Its parent's key; `None` for the root and for sources.
    pub(super) parent: Option<String>,
    /// A source, drawn left of the root with a dashed curve into it.
    pub(super) side: bool,
    /// Kept only because something under it matches the filters: drawn faint.
    pub(super) dim: bool,
    /// The kind line.
    pub(super) kind: String,
    /// The name line.
    pub(super) name: String,
    /// The chips: sync, health, and what KubeCortex AI found.
    pub(super) chips: Vec<Chip>,
    /// The left edge's colour, from the health shown.
    pub(super) edge: Option<PillTone>,
    /// The phosphor icon of the kind.
    pub(super) icon: &'static str,
}

/// One chip on a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Chip {
    /// Its tone.
    pub(super) tone: PillTone,
    /// Its words.
    pub(super) text: String,
    /// Found by KubeCortex AI from the object's own status, not the controller's verdict.
    pub(super) found: bool,
    /// The words in full when `text` is shortened for the card; they show on hover.
    pub(super) full: Option<String>,
}

/// Where a card sits: its column (depth) and row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) col: u16,
    pub(super) row: u16,
}

/// The cells of the nodes (`None` for a node not reachable from the root) and the drawing's size
/// in cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) cells: Vec<Option<Cell>>,
    pub(super) cols: u16,
    pub(super) rows: u16,
}

/// One connector: from the parent's index to the child's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Edge {
    pub(super) from: usize,
    pub(super) to: usize,
    /// Into a dimmed node: drawn faint.
    pub(super) dim: bool,
    /// From a source into the root: drawn dashed.
    pub(super) source: bool,
}

/// The cells: the mock's walk. Sources take column 0 and push the tree one column right.
pub(super) fn layout(nodes: &[GraphNode]) -> Layout {
    let mut cells: Vec<Option<Cell>> = vec![None; nodes.len()];
    let index: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.key.as_str(), i))
        .collect();
    let mut kids: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.side {
            continue;
        }
        if let Some(p) = n.parent.as_deref().and_then(|p| index.get(p)) {
            kids.entry(*p).or_default().push(i);
        }
    }
    let off = u16::from(nodes.iter().any(|n| n.side));
    let mut next_row: u16 = 0;
    if let Some(root) = nodes.iter().position(|n| n.parent.is_none() && !n.side) {
        place(root, off, &kids, &mut cells, &mut next_row);
        let root_row = cells.get(root).copied().flatten().map_or(0, |c| c.row);
        let mut row = root_row;
        for (i, n) in nodes.iter().enumerate() {
            if n.side
                && let Some(cell) = cells.get_mut(i)
            {
                *cell = Some(Cell { col: 0, row });
                row = row.saturating_add(1);
            }
        }
    }
    let cols = cells
        .iter()
        .flatten()
        .map(|c| c.col.saturating_add(1))
        .max()
        .unwrap_or(0);
    let rows = cells
        .iter()
        .flatten()
        .map(|c| c.row.saturating_add(1))
        .max()
        .unwrap_or(0);
    Layout { cells, cols, rows }
}

/// Places `node` at column `col`: a leaf takes the next row, a parent its first child's row.
fn place(
    node: usize,
    col: u16,
    kids: &BTreeMap<usize, Vec<usize>>,
    cells: &mut [Option<Cell>],
    next_row: &mut u16,
) {
    // A node already placed (a loop of parents) is not walked again.
    if cells.get(node).copied().flatten().is_some() {
        return;
    }
    // Mark it first so a loop below it stops here.
    if let Some(cell) = cells.get_mut(node) {
        *cell = Some(Cell {
            col,
            row: *next_row,
        });
    }
    let children = kids.get(&node).map_or(&[][..], Vec::as_slice);
    let mut first: Option<u16> = None;
    for child in children {
        let before = cells.get(*child).copied().flatten();
        if before.is_some() {
            continue;
        }
        place(*child, col.saturating_add(1), kids, cells, next_row);
        if let Some(c) = cells.get(*child).copied().flatten() {
            first = Some(first.map_or(c.row, |f| f.min(c.row)));
        }
    }
    let row = first.unwrap_or_else(|| {
        let row = *next_row;
        *next_row = next_row.saturating_add(1);
        row
    });
    if let Some(cell) = cells.get_mut(node) {
        *cell = Some(Cell { col, row });
    }
}

/// The connectors: one per placed node with a placed parent, and one from each source into the
/// root.
pub(super) fn edges(nodes: &[GraphNode], layout: &Layout) -> Vec<Edge> {
    let placed = |i: usize| layout.cells.get(i).copied().flatten().is_some();
    let index: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.key.as_str(), i))
        .collect();
    let root = nodes.iter().position(|n| n.parent.is_none() && !n.side);
    let mut out = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if !placed(i) {
            continue;
        }
        if n.side {
            if let Some(r) = root.filter(|r| placed(*r)) {
                out.push(Edge {
                    from: i,
                    to: r,
                    dim: false,
                    source: true,
                });
            }
            continue;
        }
        if let Some(p) = n.parent.as_deref().and_then(|p| index.get(p)).copied()
            && placed(p)
        {
            out.push(Edge {
                from: p,
                to: i,
                dim: n.dim,
                source: false,
            });
        }
    }
    out
}

/// A card's rectangle in drawing units (top left at the drawing's origin).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn card_rect(cell: Cell) -> Rect {
    Rect::from_min_size(
        pos2(f32::from(cell.col) * COL_W, f32::from(cell.row) * ROW_H),
        vec2(NODE_W, NODE_H),
    )
}

/// The drawing's size in drawing units.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn extent(layout: &Layout) -> egui::Vec2 {
    let cols = f32::from(layout.cols.max(1));
    let rows = f32::from(layout.rows.max(1));
    vec2(
        cols * COL_W - (COL_W - NODE_W),
        rows * ROW_H - (ROW_H - NODE_H),
    )
}

/// The cubic curve of a connector: from the right middle of `from` to the left middle of `to`,
/// both control points at the middle x (the mock's `C${m} ${y1},${m} ${y2}`).
pub(super) fn edge_points(from: Rect, to: Rect) -> [Pos2; 4] {
    let a = pos2(from.right(), from.center().y);
    let b = pos2(to.left(), to.center().y);
    let m = f32::midpoint(a.x, b.x);
    [a, pos2(m, a.y), pos2(m, b.y), b]
}

/// The zoom: Fit (the default), or a fixed percentage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum GraphZoom {
    /// Scaled to the pane's width, never above 100% (the mock's `atzoom: "fit"`).
    #[default]
    Fit,
    /// A fixed scale in percent.
    Percent(u16),
}

/// One zoom step (the mock's 25%) and the limits.
const STEP: u16 = 25;
const RANGE: (u16, u16) = (25, 200);

impl GraphZoom {
    /// One step in or out; leaving Fit starts from the scale Fit chose.
    fn step(self, zoom_in: bool, fit: u16) -> Self {
        let from = match self {
            Self::Fit => fit,
            Self::Percent(p) => p,
        };
        let next = if zoom_in {
            from.saturating_add(STEP)
        } else {
            from.saturating_sub(STEP)
        };
        Self::Percent(next.clamp(RANGE.0, RANGE.1))
    }
}

/// What a frame of the graph did.
#[derive(Debug, Default)]
pub(super) struct Drawn {
    /// The connectors painted.
    pub(super) connectors: usize,
    /// The node clicked, by index.
    pub(super) clicked: Option<usize>,
}

/// Fit's scale for a drawing `width` units wide in `room` points: never above 1.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn fit_scale(width: f32, room: f32) -> f32 {
    ((room - 32.0) / width.max(1.0)).clamp(0.25, 1.0)
}

/// A scale as a whole percentage.
#[expect(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "display of a layout scale (rule A8); clamped to 0..=1000 first"
)]
fn percent(k: f32) -> u16 {
    (k * 100.0).round().clamp(0.0, 1000.0) as u16
}

/// The zoom buttons (the mock's `.w29zoom`): −, the level (click for 100%), + and Fit, drawn in
/// a right-to-left row (so added last first).
pub(super) fn zoom_controls(ui: &mut Ui, zoom: &mut GraphZoom, fit: u16) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let button = |ui: &mut Ui, text: &str, name: &str| {
        let response = ui
            .add(egui::Button::new(RichText::new(text).size(13.0)).frame(false))
            .on_hover_text(name);
        let label = name.to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
        response.clicked()
    };
    if button(
        ui,
        egui_phosphor::regular::ARROWS_OUT_LINE_HORIZONTAL,
        "Fit to width",
    ) {
        *zoom = GraphZoom::Fit;
    }
    if button(ui, egui_phosphor::regular::PLUS, "Zoom in") {
        *zoom = zoom.step(true, fit);
    }
    let level = match *zoom {
        GraphZoom::Fit => "Fit".to_owned(),
        GraphZoom::Percent(p) => format!("{p}%"),
    };
    if button(ui, &level, "Actual size") {
        *zoom = GraphZoom::Percent(100);
    }
    if button(ui, egui_phosphor::regular::MINUS, "Zoom out") {
        *zoom = zoom.step(false, fit);
    }
}

/// Fit's percentage for `nodes` in `room` points, for the zoom buttons drawn before the graph.
pub(super) fn fit_percent(nodes: &[GraphNode], room: f32) -> u16 {
    percent(fit_scale(extent(&layout(nodes)).x, room))
}

/// Draws the graph in a scroll area (pan) at the zoom; returns the connectors painted and the
/// card clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    nodes: &[GraphNode],
    zoom: GraphZoom,
    selected: Option<&str>,
) -> Drawn {
    let laid = layout(nodes);
    let size = extent(&laid);
    let room = ui.available_width();
    let k = match zoom {
        GraphZoom::Fit => fit_scale(size.x, room),
        GraphZoom::Percent(p) => f32::from(p) / 100.0,
    };
    let links = edges(nodes, &laid);
    ScrollArea::both()
        .id_salt("argo-graph")
        .auto_shrink([false, true])
        .max_height(ui.available_height().max(320.0))
        .show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(size * k + vec2(16.0, 16.0), Sense::hover());
            let origin = rect.min + vec2(8.0, 8.0);
            let at = |r: Rect| Rect::from_min_size(origin + r.min.to_vec2() * k, r.size() * k);
            let p = ctx.theme.palette;
            let painter = ui.painter_at(rect);
            let mut drawn = Drawn::default();
            for e in &links {
                let (Some(Some(a)), Some(Some(b))) = (
                    laid.cells.get(e.from).copied(),
                    laid.cells.get(e.to).copied(),
                ) else {
                    continue;
                };
                let points = edge_points(at(card_rect(a)), at(card_rect(b)));
                let color = if e.dim {
                    p.line_2.gamma_multiply(0.4)
                } else {
                    p.line_2
                };
                let stroke = Stroke::new(1.5, color);
                if e.source {
                    let curve = egui::epaint::CubicBezierShape::from_points_stroke(
                        points,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    );
                    let line = curve.flatten(Some(0.5));
                    painter.extend(egui::Shape::dashed_line(&line, stroke, 4.0, 3.0));
                } else {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        points,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    ));
                }
                drawn.connectors = drawn.connectors.saturating_add(1);
            }
            let mut cards = 0_usize;
            for (i, n) in nodes.iter().enumerate() {
                let Some(Some(cell)) = laid.cells.get(i).copied() else {
                    continue;
                };
                let r = at(card_rect(cell));
                if card(ui, ctx, n, r, (k, selected == Some(n.key.as_str()))) {
                    drawn.clicked = Some(i);
                }
                cards = cards.saturating_add(1);
            }
            // For the tests: the cards and connectors this frame drew.
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("argo-graph-drawn"), (cards, drawn.connectors));
            });
            drawn
        })
        .inner
}

/// One card at `rect`, scaled by `k`, painted (so text and chips scale with the zoom, as the
/// mock's CSS transform does); returns whether it was clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn card(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    node: &GraphNode,
    rect: Rect,
    (scale, on): (f32, bool),
) -> bool {
    let pal = ctx.theme.palette;
    let response = ui.interact(
        rect,
        ui.id().with(("graph-node", &node.key)),
        Sense::click(),
    );
    let label = format!("{} {}", node.kind, node.name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let fade = if node.dim { 0.4 } else { 1.0 };
    let faded = |color: Color32| color.gamma_multiply(fade);
    let painter = ui.painter_at(rect.expand(1.0));
    let radius = CornerRadius::same(ctx.theme.radii.m);
    let hover = response.hovered();
    painter.rect(
        rect,
        radius,
        faded(if hover { pal.sheet_2 } else { pal.sheet }),
        Stroke::new(1.0, faded(if on { pal.accent } else { pal.line })),
        egui::StrokeKind::Inside,
    );
    let edge = node.edge.map_or(pal.line_2, |tone| tone.colors(&pal).0);
    painter.rect_filled(
        Rect::from_min_size(rect.min, vec2(3.0 * scale, rect.height())),
        CornerRadius {
            nw: ctx.theme.radii.m,
            sw: ctx.theme.radii.m,
            ne: 0,
            se: 0,
        },
        faded(edge),
    );
    let left = rect.left() + 12.0 * scale;
    let width = rect.width() - 20.0 * scale;
    let text = |s: &str, font: egui::FontId, color: Color32, at: Pos2, max: f32| {
        let galley = painter.layout(s.to_owned(), font, faded(color), f32::INFINITY);
        let galley = if galley.size().x > max {
            truncate(&painter, s, &galley.job.sections, max)
        } else {
            galley
        };
        let w = galley.size().x;
        painter.galley(at, galley, faded(color));
        w
    };
    let kind_font = egui::FontId::proportional(10.5 * scale);
    let icon_w = text(
        node.icon,
        kind_font.clone(),
        pal.ink_3,
        pos2(left, rect.top() + 7.0 * scale),
        width,
    );
    text(
        &node.kind,
        kind_font,
        pal.ink_3,
        pos2(left + icon_w + 4.0 * scale, rect.top() + 7.0 * scale),
        width - icon_w - 4.0 * scale,
    );
    text(
        &node.name,
        crate::theme::semibold_font(12.5 * scale),
        pal.ink,
        pos2(left, rect.top() + 22.0 * scale),
        width,
    );
    chips(&painter, &pal, node, (rect, left), (scale, fade));
    let tip = chip_tip(node);
    let response = if tip.is_empty() {
        response
    } else {
        response.on_hover_text(tip)
    };
    response.clicked()
}

/// The chips of a card in one row, cut where the card ends.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn chips(
    painter: &egui::Painter,
    pal: &crate::theme::Palette,
    node: &GraphNode,
    (rect, left): (Rect, f32),
    (scale, fade): (f32, f32),
) {
    let faded = |color: Color32| color.gamma_multiply(fade);
    let mut x = left;
    let y = rect.top() + 42.0 * scale;
    for chip in &node.chips {
        let (ink, soft) = chip.tone.colors(pal);
        let font = egui::FontId::proportional(10.0 * scale);
        let galley = painter.layout_no_wrap(chip.text.clone(), font, faded(ink));
        let w = galley.size().x + 16.0 * scale;
        let room = rect.right() - 8.0 * scale - x;
        if room < 24.0 * scale {
            break;
        }
        let w = w.min(room);
        let chip_rect = Rect::from_min_size(pos2(x, y), vec2(w, 15.0 * scale));
        painter.rect_filled(chip_rect, CornerRadius::same(8), faded(soft));
        if chip.found {
            painter.rect_stroke(
                chip_rect,
                CornerRadius::same(8),
                Stroke::new(1.0, faded(ink)),
                egui::StrokeKind::Inside,
            );
        }
        painter.circle_filled(
            pos2(x + 6.0 * scale, chip_rect.center().y),
            2.5 * scale,
            faded(ink),
        );
        let clip = painter.with_clip_rect(chip_rect.shrink(1.0));
        clip.galley(
            pos2(
                x + 11.0 * scale,
                chip_rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            faded(ink),
        );
        x += w + 4.0 * scale;
    }
}

/// The hover words of a card: what a found chip means, and the full words of a shortened chip.
fn chip_tip(n: &GraphNode) -> String {
    let mut lines: Vec<&str> = Vec::new();
    if n.chips.iter().any(|c| c.found) {
        lines.push(FOUND_TIP);
    }
    lines.extend(n.chips.iter().filter_map(|c| c.full.as_deref()));
    lines.join("\n")
}

/// `s` cut to `max` points with an ellipsis.
fn truncate(
    painter: &egui::Painter,
    s: &str,
    sections: &[egui::text::LayoutSection],
    max: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = sections
        .first()
        .map_or_else(egui::FontId::default, |x| x.format.font_id.clone());
    let color = sections.first().map_or(Color32::GRAY, |x| x.format.color);
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max);
    painter.layout_job(job)
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the mock's `w29Graph` (`design/mock/index.html`, owner approved
    //! 2026-12-06): a leaf takes the next row, a parent its smallest child row; the column is the
    //! depth, shifted one right when there are sources; cards are 210 by 64 on a 246 by 74
    //! pitch; a connector runs from the parent's right middle to the child's left middle with both
    //! control points at the middle x. Every expected cell below is worked by hand from that.
    use super::*;

    fn node(key: &str, parent: Option<&str>) -> GraphNode {
        GraphNode {
            key: key.to_owned(),
            parent: parent.map(str::to_owned),
            side: false,
            dim: false,
            kind: "Kind".to_owned(),
            name: key.to_owned(),
            chips: Vec::new(),
            edge: None,
            icon: "",
        }
    }

    fn cell(l: &Layout, i: usize) -> (u16, u16) {
        let c = l.cells.get(i).copied().flatten().expect("placed");
        (c.col, c.row)
    }

    /// app → dep → rs → (p1, p2); app → svc; app → cm.
    fn tree() -> Vec<GraphNode> {
        vec![
            node("app", None),
            node("dep", Some("app")),
            node("rs", Some("dep")),
            node("p1", Some("rs")),
            node("p2", Some("rs")),
            node("svc", Some("app")),
            node("cm", Some("app")),
        ]
    }

    #[test]
    fn columns_are_depth_and_rows_follow_the_leaves() {
        // Leaves in walk order: p1 row 0, p2 row 1, svc row 2, cm row 3. rs and dep take their
        // first child's row (0); app takes dep's (0).
        let l = layout(&tree());
        assert_eq!(cell(&l, 0), (0, 0), "app");
        assert_eq!(cell(&l, 1), (1, 0), "dep");
        assert_eq!(cell(&l, 2), (2, 0), "rs");
        assert_eq!(cell(&l, 3), (3, 0), "p1");
        assert_eq!(cell(&l, 4), (3, 1), "p2");
        assert_eq!(cell(&l, 5), (1, 2), "svc");
        assert_eq!(cell(&l, 6), (1, 3), "cm");
        assert_eq!((l.cols, l.rows), (4, 4));
    }

    #[test]
    fn a_source_takes_column_zero_and_the_tree_moves_right() {
        let mut nodes = tree();
        let mut src = node("src", None);
        src.side = true;
        nodes.push(src);
        let l = layout(&nodes);
        assert_eq!(cell(&l, 0), (1, 0), "app moved right");
        assert_eq!(cell(&l, 7), (0, 0), "the source beside the root's row");
        let e = edges(&nodes, &l);
        assert!(e.iter().any(|e| e.from == 7 && e.to == 0 && e.source));
    }

    #[test]
    fn n_nodes_have_n_minus_one_connectors_and_a_dimmed_child_a_faint_one() {
        let mut nodes = tree();
        if let Some(n) = nodes.get_mut(5) {
            n.dim = true;
        }
        let l = layout(&nodes);
        let e = edges(&nodes, &l);
        assert_eq!(e.len(), nodes.len() - 1);
        assert!(e.iter().any(|e| e.to == 5 && e.dim));
        assert_eq!(e.iter().filter(|e| e.dim).count(), 1);
    }

    #[test]
    fn a_connector_runs_from_the_parents_right_middle_to_the_childs_left_middle() {
        // app (0,0) → svc (1,2): app's right middle is (210, 32); svc's left middle is
        // (246, 2 * 74 + 32) = (246, 180); the middle x is 228.
        let pts = edge_points(
            card_rect(Cell { col: 0, row: 0 }),
            card_rect(Cell { col: 1, row: 2 }),
        );
        assert_eq!(
            pts,
            [
                pos2(210.0, 32.0),
                pos2(228.0, 32.0),
                pos2(228.0, 180.0),
                pos2(246.0, 180.0)
            ]
        );
    }

    #[test]
    fn the_extent_is_the_mocks() {
        // 4 columns, 4 rows: 4 * 246 - 36 = 948 wide, 4 * 74 - 10 = 286 high.
        let l = layout(&tree());
        assert_eq!(extent(&l), vec2(948.0, 286.0));
    }

    #[test]
    fn a_node_whose_parent_is_not_drawn_is_left_out_and_a_loop_ends() {
        let mut nodes = tree();
        nodes.push(node("orphan", Some("gone")));
        nodes.push(node("a", Some("b")));
        nodes.push(node("b", Some("a")));
        let l = layout(&nodes);
        assert!(
            l.cells.get(7).copied().flatten().is_none(),
            "no parent drawn"
        );
        assert!(
            l.cells.get(8).copied().flatten().is_none(),
            "a loop off the root"
        );
        assert_eq!(edges(&nodes, &l).len(), 6);
    }

    #[test]
    fn zoom_steps_leave_fit_from_its_scale_and_stay_in_range() {
        assert_eq!(GraphZoom::Fit.step(true, 80), GraphZoom::Percent(105));
        assert_eq!(
            GraphZoom::Percent(25).step(false, 80),
            GraphZoom::Percent(25)
        );
        assert_eq!(
            GraphZoom::Percent(200).step(true, 80),
            GraphZoom::Percent(200)
        );
    }
}
