//! The one top bar and the content under it (Wave 22, Y1 to Y4): the tabs, then the namespace
//! field and the freshness pill, then search, terminal and Assistant, and the window buttons when
//! they are set to the right. Empty bar space moves the window.
//!
//! Everything right of the tabs is drawn from the right edge inwards at its own width: the tools
//! first, then the pill and the field (by the screen, through [`ContentCtx`]), and the tab strip
//! last, in exactly the room that is left. So nothing in the bar can overlap, and what gives way
//! when the window is narrow is the strip, which scrolls.

use super::{
    ContentCtx, ContextView, LineKind, Shell, ShellEvent, ShellView, chrome, list_filter,
    protected_strip, scope, tabs, tools, window_frame,
};
use crate::theme::{Palette, Theme};
use egui::{
    Align, Color32, Context, CornerRadius, Layout, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, epaint::Vertex,
};
use std::cell::Cell;

/// The bar's height (`.topbar{min-height:46px}`).
pub(super) const HEIGHT: f32 = 46.0;
/// The height of the controls in it.
pub(super) const CONTROL: f32 = 30.0;
/// The space between two parts of the bar (`.tb22{gap:8px}`, `.topbar{gap:10px}`).
const GAP: f32 = 10.0;
/// The tabs always keep this much room: one tab, its chevrons and the All tabs button.
const STRIP_MIN: f32 = 140.0;
/// The margins of the rounded sheets (`margin:0 8px 6px 0`).
pub(crate) const SHEET_RIGHT: i8 = 8;
/// See [`SHEET_RIGHT`].
pub(crate) const SHEET_BOTTOM: i8 = 6;

/// Whether the window is narrower than the bar's full form (`@media (max-width:1239px)`): the
/// field is then its namespace token and the pill its first words.
pub(super) fn compact(ctx: &Context) -> bool {
    ctx.content_rect().width() < 1240.0
}

/// What is left of `free` once something was drawn in it from `left` on.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn left_of(free: Rect, left: f32) -> Rect {
    let right = (left - GAP).max(free.left());
    Rect::from_min_max(free.min, Pos2::new(right, free.bottom()))
}

/// How far left the field may reach in `free`: the tabs keep [`STRIP_MIN`], but while the field is
/// in use in a narrow window it may take their room.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn field_room(free: Rect, in_use: bool) -> f32 {
    let keep = if in_use { 0.0 } else { STRIP_MIN };
    (free.width() - keep).max(0.0)
}

/// A child of `ui` in `free` that places widgets from the right edge inwards.
pub(super) fn from_right(ui: &mut Ui, free: Rect) -> Ui {
    // `ui` may be a list narrowed by a side pane: the child gets the bar's own clip, so it is
    // drawn and can be clicked.
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(free)
            .layout(Layout::right_to_left(Align::Center)),
    );
    row.set_clip_rect(free.expand(3.0));
    row
}

impl Shell {
    /// Draws the bar, the protected strip and the content slot.
    pub(super) fn main_sheet(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        view: &ShellView<'_>,
        current_view: Option<&ContextView>,
        events: &mut Vec<ShellEvent>,
        content: impl FnOnce(&mut Ui, &mut ContentCtx<'_>),
    ) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = ui.input(|i| i.time);
        let free = self.open_bar(ui, theme, events);
        if let Some(id) = view.current
            && let Some(picked) = scope::begin(ui.ctx(), id, view.scope, view.namespaces)
        {
            events.push(ShellEvent::ScopeChanged(picked));
        }
        if let Some(context) = current_view {
            protected_strip::show(ui, theme, context);
        }
        ui.spacing_mut().item_spacing.y = theme.spacing.item_y;
        let slot = ui.available_rect_before_wrap();
        let key = self.context.clone().map(|c| (c, self.current));
        let filter = key
            .as_ref()
            .and_then(|k| self.filters.remove(k))
            .unwrap_or_default();
        let mut ctx = ContentCtx {
            theme: *theme,
            nav: self.current,
            view: *view,
            reduce_motion: self.reduce_motion,
            events,
            tab_actions: Vec::new(),
            closed: (!self.has_tab()).then(|| self.tabs.closed_tabs()),
            header: Cell::new(Some(free)),
            header_kind: Cell::new(None),
            reading_again: Cell::new(None),
            filter,
        };
        content(ui, &mut ctx);
        let kind = ctx.header_kind();
        chrome::set_header_state(ui.ctx(), kind.is_some());
        // A screen without a list filter gets the namespace field by itself (N5).
        if current_view.is_some()
            && ctx.has_tab()
            && !chrome::current(ui.ctx()).settings_open
            && !list_filter::drawn_now(ui.ctx())
            && let Some(free) = ctx.header.get()
        {
            let left = scope::standalone(ui, theme, free);
            ctx.take_room(Some(left));
        }
        list_filter::forget_focus(ui.ctx());
        let room = ctx.header.get().unwrap_or(free);
        let filter = std::mem::take(&mut ctx.filter);
        let actions = std::mem::take(&mut ctx.tab_actions);
        if let Some(key) = key
            && !filter.is_empty()
        {
            self.filters.insert(key, filter);
        }
        loading_sweep(ui, kind, slot);
        for action in actions {
            self.apply_tab(action, events, now);
        }
        self.tab_strip(ui, theme, view, room, events);
        // A preview tab is kept once it is used: a click in its content (UXR-T5).
        let used = ui.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer.interact_pos().is_some_and(|at| slot.contains(at))
        });
        if used && self.active_is_preview() {
            self.keep_current();
        }
    }

    /// Takes the bar's place at the top of `ui`: the region that moves the window, then the tools
    /// at its right end. Returns the room left for the tabs, the field and the pill.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn open_bar(&mut self, ui: &mut Ui, theme: &Theme, events: &mut Vec<ShellEvent>) -> Rect {
        let full = ui.available_rect_before_wrap();
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), HEIGHT));
        window_frame::drag_region(ui, bar, "top-bar");
        let inner = bar.shrink2(Vec2::new(0.0, (HEIGHT - CONTROL) / 2.0));
        let right = if window_frame::buttons_at_right(ui.ctx()) {
            window_frame::RIGHT_INSET
        } else {
            10.0
        };
        // macOS draws its own buttons at the window's top left: when the sidebar is dropped or
        // folded to icons, the bar starts under them and keeps clear of them (Wave 28).
        let system = match window_frame::platform(ui.ctx()) {
            window_frame::Platform::MacOs => (window_frame::SYSTEM_STRIP_W - bar.left()).max(0.0),
            window_frame::Platform::Linux | window_frame::Platform::Windows => 0.0,
        };
        let inner = Rect::from_min_max(
            inner.min + Vec2::new(4.0 + system, 0.0),
            inner.max - Vec2::new(right, 0.0),
        );
        let mut actions = Vec::new();
        let mut row = from_right(ui, inner);
        tools::right_tools(
            &mut row,
            theme,
            (self.dock_open, self.assistant_open),
            &mut actions,
        );
        let left = row.min_rect().left();
        ui.advance_cursor_after_rect(bar);
        let now = ui.input(|i| i.time);
        for action in actions {
            self.apply_tab(action, events, now);
        }
        left_of(inner, left)
    }

    /// The tabs, in the room the rest of the bar left them.
    fn tab_strip(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        view: &ShellView<'_>,
        room: Rect,
        events: &mut Vec<ShellEvent>,
    ) {
        let now = ui.input(|i| i.time);
        if room.width() < tabs::ALL_TABS {
            return;
        }
        let mut strip = std::mem::take(&mut self.strip);
        let bar = tabs::Bar {
            groups: self.bar_groups(view),
            zone: view.zone,
        };
        let mut row = ui.new_child(
            UiBuilder::new()
                .id_salt("tab-strip-row")
                .max_rect(room)
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(room.expand(3.0));
        let actions = tabs::tab_strip(&mut row, theme, &bar, &mut strip);
        drop(bar);
        self.strip = strip;
        self.notice = tabs::notice(ui, theme, self.notice, room.right_bottom(), now);
        if !actions.is_empty() {
            // The content was drawn before the tab was chosen: draw it again.
            ui.ctx().request_repaint();
        }
        for routed in actions {
            self.apply_routed(routed, events, now);
        }
    }
}

/// While the first answer, or a new one, is awaited, a sweep runs along the top of the content
/// (Wave 18).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn loading_sweep(ui: &Ui, kind: Option<LineKind>, slot: Rect) {
    match kind {
        Some(LineKind::Connecting | LineKind::Rereading) => {
            let corner = f32::from(Theme::light().radii.xl);
            crate::skeleton::edge_sweep(
                ui,
                slot.left() + corner,
                slot.right() - f32::from(SHEET_RIGHT) - corner,
                slot.top() + 1.0,
            );
        }
        Some(
            LineKind::Live
            | LineKind::Stale
            | LineKind::Part
            | LineKind::Snapshot
            | LineKind::Down
            | LineKind::Unsupported
            | LineKind::ConnectingSlow,
        )
        | None => {}
    }
}

/// Draws `add` in the rounded content sheet that fills `ui` (Y5, `body.look22 .body-wrap`).
pub fn sheet(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let full = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(
        full.min,
        full.max - Vec2::new(f32::from(SHEET_RIGHT), f32::from(SHEET_BOTTOM)),
    );
    let p = &theme.palette;
    let radius = CornerRadius::same(theme.radii.xl);
    ui.painter().add(theme.shadows.sh_2.as_shape(rect, radius));
    ui.painter().rect_filled(rect, radius, p.sheet);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add(&mut child);
    round_corners(ui, p, rect, theme.radii.xl);
    ui.advance_cursor_after_rect(full);
}

/// Cuts the corners of what was drawn in `rect`: a clip is square, so a pane that reaches the
/// corner is painted over with the window's colour, and the outline goes on top.
pub(crate) fn round_corners(ui: &Ui, p: &Palette, rect: Rect, radius: u8) {
    for corner in [
        (rect.left_top(), Vec2::new(1.0, 1.0)),
        (rect.right_top(), Vec2::new(-1.0, 1.0)),
        (rect.left_bottom(), Vec2::new(1.0, -1.0)),
        (rect.right_bottom(), Vec2::new(-1.0, -1.0)),
    ] {
        ui.painter()
            .add(outside_corner(corner, f32::from(radius), p.chrome));
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, p.line),
        StrokeKind::Inside,
    );
}

/// The part of a square corner that lies outside its arc, as a fan of triangles from the corner.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn outside_corner((at, inwards): (Pos2, Vec2), radius: f32, fill: Color32) -> Shape {
    const STEPS: u8 = 8;
    let mut mesh = Mesh::default();
    let point = |pos: Pos2| Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color: fill,
    };
    mesh.vertices.push(point(at));
    for step in 0..=STEPS {
        let angle = std::f32::consts::FRAC_PI_2 * f32::from(step) / f32::from(STEPS);
        let (sin, cos) = angle.sin_cos();
        let arc = Vec2::new(radius * (1.0 - cos), radius * (1.0 - sin));
        mesh.vertices.push(point(at + arc * inwards));
        if step > 0 {
            mesh.add_triangle(0, u32::from(step), u32::from(step) + 1);
        }
    }
    Shape::mesh(mesh)
}
