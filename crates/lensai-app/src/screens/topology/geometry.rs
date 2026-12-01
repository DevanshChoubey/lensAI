//! Where nodes sit on the canvas. The layout gives integer layers and rows (rule A8); this turns
//! them into points with the mock's sizes (`TOPO_L`, `TOPO_W`, `TOPO_GAP`, `TOPO_ROW` in
//! `design/mock/index.html`), scaled to fit the pane. Nothing is placed by guesswork: a node
//! without a cell is not drawn.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// The mock's left margin, in its 1030-wide drawing units.
const LEFT: f32 = 20.0;
/// The mock's node width.
const NODE_W: f32 = 150.0;
/// The mock's node height.
const NODE_H: f32 = 60.0;
/// The mock's gap between layers.
const GAP: f32 = 22.0;
/// The mock's distance between rows.
const ROW: f32 = 92.0;
/// The mock's top margin.
const TOP: f32 = 24.0;
/// The smallest scale: below it the canvas scrolls instead of shrinking the text further.
const MIN_SCALE: f32 = 0.6;
/// The largest scale Fit chooses: never above 100% (U17), so a wide pane does not blow the nodes
/// up.
const MAX_SCALE: f32 = 1.0;

/// Drawing units to points for one frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct Scale {
    /// Points per drawing unit.
    pub(super) k: f32,
    /// Where drawing unit (0, 0) is.
    pub(super) origin: Pos2,
}

/// The drawing's size in drawing units for `layers` and `rows` (as the mock's viewBox: a left
/// margin, the layers and gaps, and a margin below the last row).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn extent(layers: u16, rows: u16) -> Vec2 {
    let layers = layers.max(1);
    let rows = rows.max(1);
    vec2(
        LEFT + f32::from(layers) * NODE_W + f32::from(layers - 1) * GAP,
        TOP + f32::from(rows - 1) * ROW + NODE_H + TOP,
    )
}

impl Scale {
    /// The scale that fits `extent` into `width` points, within the limits above.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn fit(extent: Vec2, width: f32, origin: Pos2) -> Self {
        let k = (width / extent.x.max(1.0)).clamp(MIN_SCALE, MAX_SCALE);
        Self { k, origin }
    }

    /// The size of the drawing in points.
    pub(super) fn size(self, extent: Vec2) -> Vec2 {
        extent * self.k
    }

    /// The node's rectangle, for the cell (`layer`, `row`).
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn node(self, layer: u16, row: u16) -> Rect {
        let x = LEFT + f32::from(layer) * (NODE_W + GAP);
        let y = TOP + f32::from(row) * ROW;
        Rect::from_min_size(
            self.origin + vec2(x, y) * self.k,
            vec2(NODE_W, NODE_H) * self.k,
        )
    }

    /// A length in drawing units, in points.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn len(self, units: f32) -> f32 {
        units * self.k
    }
}

/// The four points of the cubic curve of an edge from `from` to `to` (the mock's path: it leaves
/// the right middle of the source and enters the left middle of the target with a 12-unit
/// stub). An edge that runs backwards (the layout reversed it to break a cycle) would cross
/// the nodes in between, so it leaves and enters from below instead.
pub(super) fn edge_points(scale: Scale, from: Rect, to: Rect) -> [Pos2; 4] {
    let stub = scale.len(12.0);
    if from.right() <= to.left() {
        let a = pos2(from.right(), from.center().y);
        let b = pos2(to.left(), to.center().y);
        return [a, a + vec2(stub, 0.0), b - vec2(stub, 0.0), b];
    }
    let drop = scale.len(40.0);
    let a = pos2(from.center().x, from.bottom());
    let b = pos2(to.center().x, to.bottom());
    [a, a + vec2(0.0, drop), b + vec2(0.0, drop), b]
}

/// Points along the cubic curve through `p`, from its first point to its last.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
pub(super) fn sample(p: [Pos2; 4]) -> Vec<Pos2> {
    const STEPS: u8 = 24;
    (0..=STEPS)
        .map(|i| {
            let t = f32::from(i) / f32::from(STEPS);
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let at = |f: fn(&Pos2) -> f32| p.iter().zip(w).map(|(q, w)| f(q) * w).sum::<f32>();
            pos2(at(|q| q.x), at(|q| q.y))
        })
        .collect()
}

/// A scale as a whole percentage, for the zoom level ("Fit · 76%").
#[expect(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "display of a layout scale (rule A8); the value is clamped to 0..=1000 first"
)]
pub(super) fn percent(k: f32) -> u16 {
    (k * 100.0).round().clamp(0.0, 1000.0) as u16
}
