//! The window's own frame (Wave 22, Y4): the app has no system title bar, so it draws the window
//! buttons, moves the window by dragging empty bar space and resizes it from thin edge zones.
//!
//! Linux and Windows build the window without decorations (`main.rs`) and the app does all of it.
//! macOS keeps the system's traffic lights over a full-size content view: the left dots are not
//! drawn there, but their space stays, and the right buttons and resize zones are not drawn.
//!
//! The top bar holds [`drag_region`] and [`right_buttons`], the rail [`rail_dots`]. The windows that
//! have neither bar nor rail (the lock screen, no cluster backend) start with [`title_strip`], so
//! every window can be moved, resized and closed. The app lays [`resize_zones`] over each frame.

use crate::theme::{self, Theme, icons};
use egui::{
    Align2, Area, Color32, Context, CursorIcon, FontId, Id, Order, Pos2, Rect, Response, Sense,
    Stroke, Ui, Vec2, ViewportCommand, WidgetInfo, WidgetType, viewport::ResizeDirection,
};
use lensai_core::WindowButtons;

/// The operating systems the frame treats differently. Anything else (the BSDs) draws its own
/// frame like Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// macOS: the system draws the traffic lights.
    MacOs,
    /// Windows: the app draws the frame; the buttons default to the right.
    Windows,
    /// Linux and the rest: the app draws the frame; the buttons default to the left.
    Linux,
}

impl Platform {
    /// The platform this build runs on.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    /// Whether the app draws the window buttons, the drag region and the resize zones.
    pub const fn app_draws_frame(self) -> bool {
        match self {
            Self::MacOs => false,
            Self::Windows | Self::Linux => true,
        }
    }

    /// The default placement of the buttons.
    pub const fn default_buttons(self) -> WindowButtons {
        match self {
            Self::Windows => WindowButtons::Right,
            Self::MacOs | Self::Linux => WindowButtons::Left,
        }
    }
}

/// What a window button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    /// Close the window.
    Close,
    /// Minimise it.
    Minimise,
    /// Maximise it, or restore it when already maximised.
    Maximise,
}

impl WindowAction {
    /// The name on the tooltip and for assistive tools. The maximise button says what a click
    /// does now.
    pub const fn label(self, maximized: bool) -> &'static str {
        match (self, maximized) {
            (Self::Close, _) => "Close",
            (Self::Minimise, _) => "Minimise",
            (Self::Maximise, false) => "Maximise",
            (Self::Maximise, true) => "Restore",
        }
    }

    /// The command a click sends.
    pub const fn command(self, maximized: bool) -> ViewportCommand {
        match self {
            Self::Close => ViewportCommand::Close,
            Self::Minimise => ViewportCommand::Minimized(true),
            Self::Maximise => ViewportCommand::Maximized(!maximized),
        }
    }
}

/// Whether the window is maximised now, as the platform reports it (unknown counts as not).
fn is_maximized(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn buttons_id() -> Id {
    Id::new("window-buttons-placement")
}

/// Tells the frame where the user wants the window buttons (the saved setting). Until it is
/// called, the platform's default applies.
pub fn publish_buttons(ctx: &Context, buttons: WindowButtons) {
    ctx.data_mut(|d| d.insert_temp(buttons_id(), buttons));
}

/// Where the window buttons sit now: the published setting, else the platform's default.
pub fn buttons(ctx: &Context) -> WindowButtons {
    ctx.data(|d| d.get_temp::<WindowButtons>(buttons_id()))
        .unwrap_or_else(|| Platform::current().default_buttons())
}

/// Whether the app draws its own buttons at the right end of the bar.
pub fn buttons_at_right(ctx: &Context) -> bool {
    Platform::current().app_draws_frame() && buttons(ctx) == WindowButtons::Right
}

/// The space kept right of the right-hand buttons: the corner that resizes the window is no part
/// of Close.
pub const RIGHT_INSET: f32 = CORNER;

/// Height of the strip at the top of the rail that holds the dots (`.wctl{height:34px}`).
pub const DOTS_STRIP_H: f32 = 34.0;
/// Diameter of one dot.
const DOT: f32 = 12.0;
/// Gap between dots.
const DOT_GAP: f32 = 8.0;
/// Size of the round buttons at the end of the bar, and the gap between them.
const BUTTON: f32 = 30.0;
const BUTTON_GAP: f32 = 2.0;
/// Height of [`title_strip`].
const STRIP_H: f32 = 46.0;

/// The three dots at the top of the rail, or, where the system draws its own, the space for
/// them. Draws nothing and takes no space when the buttons are set to the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn rail_dots(ui: &mut Ui) {
    let platform = Platform::current();
    let draws = platform.app_draws_frame();
    if draws && buttons(ui.ctx()) != WindowButtons::Left {
        return;
    }
    let (strip, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), DOTS_STRIP_H),
        Sense::hover(),
    );
    if !draws {
        return;
    }
    let maximized = is_maximized(ui.ctx());
    let width = 3.0 * DOT + 2.0 * DOT_GAP;
    let left = strip.center().x - width / 2.0;
    let top = strip.center().y - DOT / 2.0;
    let dots = [
        (
            WindowAction::Close,
            Color32::from_rgb(0xFF, 0x5F, 0x57),
            icons::X,
        ),
        (
            WindowAction::Minimise,
            Color32::from_rgb(0xFE, 0xBC, 0x2E),
            icons::MINUS,
        ),
        (
            WindowAction::Maximise,
            Color32::from_rgb(0x28, 0xC8, 0x40),
            if maximized {
                icons::ARROWS_IN_SIMPLE
            } else {
                icons::ARROWS_OUT_SIMPLE
            },
        ),
    ];
    // The glyphs show while the pointer is anywhere over the group (`.wctl:hover button`).
    let group = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, DOT)).expand(4.0);
    let show_glyphs = ui.rect_contains_pointer(group);
    let mut clicked = None;
    let mut x = left;
    for (action, color, glyph) in dots {
        let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::splat(DOT));
        x += DOT + DOT_GAP;
        let label = action.label(maximized);
        let response = ui
            .interact(
                rect.expand(3.0),
                ui.id().with(("window-dot", label)),
                Sense::click(),
            )
            .on_hover_text(label);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let painter = ui.painter();
        painter.circle_filled(rect.center(), DOT / 2.0, color);
        // `box-shadow: inset 0 0 0 .5px rgba(0,0,0,.18)`: a thin dark inner edge.
        painter.circle_stroke(
            rect.center(),
            DOT / 2.0 - 0.25,
            Stroke::new(0.5, Color32::from_black_alpha(46)),
        );
        if show_glyphs {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(8.0),
                Color32::from_black_alpha(140),
            );
        }
        if response.clicked() {
            clicked = Some(action);
        }
    }
    if let Some(action) = clicked {
        ui.ctx().send_viewport_cmd(action.command(maximized));
    }
}

/// Minimise, maximise and close as round 30 px buttons, for the end of the top bar. Draws
/// nothing unless the buttons are set to the right and the app draws its own frame. Close turns
/// bad-red on hover.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn right_buttons(ui: &mut Ui, theme: &Theme) {
    if !buttons_at_right(ui.ctx()) {
        return;
    }
    let maximized = is_maximized(ui.ctx());
    let items = [
        (WindowAction::Minimise, icons::MINUS),
        (
            WindowAction::Maximise,
            if maximized {
                icons::ARROWS_IN_SIMPLE
            } else {
                icons::SQUARE
            },
        ),
        (WindowAction::Close, icons::X),
    ];
    // One piece, so the order holds in a bar that is filled from the right.
    let size = Vec2::new(3.0 * BUTTON + 2.0 * BUTTON_GAP, BUTTON);
    let (strip, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut at = strip.min;
    for (action, glyph) in items {
        let rect = Rect::from_min_size(at, Vec2::splat(BUTTON));
        at.x += BUTTON + BUTTON_GAP;
        if right_button(ui, theme, rect, (action, glyph, maximized)) {
            ui.ctx().send_viewport_cmd(action.command(maximized));
        }
    }
}

/// One of [`right_buttons`]; returns whether it was clicked.
fn right_button(
    ui: &Ui,
    theme: &Theme,
    rect: Rect,
    (action, glyph, maximized): (WindowAction, &str, bool),
) -> bool {
    let p = &theme.palette;
    let label = action.label(maximized);
    let id = ui.id().with(("window-button", label));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let (fill, ink) = match (action, response.hovered()) {
        (_, false) => (Color32::TRANSPARENT, p.ink_2),
        (WindowAction::Close, true) => (p.bad, p.on_bad),
        (WindowAction::Minimise | WindowAction::Maximise, true) => (p.sheet_3, p.ink),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(theme.radii.pill), fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(15.0),
        ink,
    );
    response.on_hover_text(label).clicked()
}

/// The strip at the top of a window that has neither rail nor bar (the lock screen, no cluster
/// backend): it moves the window and holds its buttons, on the side the user chose.
pub fn title_strip(ui: &mut Ui, theme: &Theme) {
    egui::Panel::top("window-title-strip")
        .exact_size(STRIP_H)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(theme.palette.chrome))
        .show(ui, |ui| {
            let full = ui.max_rect();
            drag_region(ui, full, "title-strip");
            let dots = Rect::from_min_size(
                full.min + Vec2::new(0.0, 6.0),
                Vec2::new(72.0, DOTS_STRIP_H),
            );
            rail_dots(&mut ui.new_child(egui::UiBuilder::new().max_rect(dots)));
            let buttons = full.shrink2(Vec2::new(RIGHT_INSET, 8.0));
            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(buttons)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right_buttons(&mut row, theme);
        });
}

/// Makes `rect` move the window: dragging it sends `StartDrag`, a double click maximises or
/// restores. Call it before drawing the controls inside `rect`, so they sit on top and only
/// empty space is the handle. Where the system draws the frame (macOS) a double click is left to
/// it. The pointer stays the arrow over it.
pub fn drag_region(ui: &mut Ui, rect: Rect, id_salt: &'static str) -> Response {
    let id = ui.id().with(("window-drag-region", id_salt));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    theme::keep_arrow(ui.ctx(), id);
    if response.double_clicked() && Platform::current().app_draws_frame() {
        let maximized = is_maximized(ui.ctx());
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    response
}

/// Thickness of an edge zone, and the side of a corner zone.
const EDGE: f32 = 5.0;
const CORNER: f32 = 12.0;

/// The eight resize zones around `window`, with their direction and cursor: four edges that stop
/// short of the corners, and four corner squares.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn zones(window: Rect) -> [(ResizeDirection, Rect, CursorIcon); 8] {
    let (l, r, t, b) = (window.left(), window.right(), window.top(), window.bottom());
    let rect = |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    [
        (
            ResizeDirection::North,
            rect(l + CORNER, t, r - CORNER, t + EDGE),
            CursorIcon::ResizeNorth,
        ),
        (
            ResizeDirection::South,
            rect(l + CORNER, b - EDGE, r - CORNER, b),
            CursorIcon::ResizeSouth,
        ),
        (
            ResizeDirection::West,
            rect(l, t + CORNER, l + EDGE, b - CORNER),
            CursorIcon::ResizeWest,
        ),
        (
            ResizeDirection::East,
            rect(r - EDGE, t + CORNER, r, b - CORNER),
            CursorIcon::ResizeEast,
        ),
        (
            ResizeDirection::NorthWest,
            rect(l, t, l + CORNER, t + CORNER),
            CursorIcon::ResizeNorthWest,
        ),
        (
            ResizeDirection::NorthEast,
            rect(r - CORNER, t, r, t + CORNER),
            CursorIcon::ResizeNorthEast,
        ),
        (
            ResizeDirection::SouthWest,
            rect(l, b - CORNER, l + CORNER, b),
            CursorIcon::ResizeSouthWest,
        ),
        (
            ResizeDirection::SouthEast,
            rect(r - CORNER, b - CORNER, r, b),
            CursorIcon::ResizeSouthEast,
        ),
    ]
}

/// The edge and corner zones that resize the window: the resize cursor over them, and a press
/// sends `BeginResize` with the right direction. Nothing where the system draws the frame, and
/// nothing while the window is maximised or full screen. The app calls it after every frame.
pub fn resize_zones(ctx: &Context) {
    if !Platform::current().app_draws_frame() {
        return;
    }
    let (maximized, fullscreen, window) = ctx.input(|i| {
        let v = i.viewport();
        (
            v.maximized.unwrap_or(false),
            v.fullscreen.unwrap_or(false),
            i.viewport_rect(),
        )
    });
    if maximized || fullscreen {
        return;
    }
    for (index, (direction, rect, cursor)) in zones(window).into_iter().enumerate() {
        let response = Area::new(Id::new(("window-resize-zone", index)))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.allocate_exact_size(rect.size(), Sense::click_and_drag())
                    .1
            })
            .inner;
        if response.hovered() {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from Wave 22 Y4 (design/mock/NOTES.md): the default is Left on Linux
    // and macOS and Right on Windows; macOS draws its own buttons, the others get the app's.
    #[test]
    fn the_default_placement_and_who_draws_the_frame_follow_the_platform() {
        assert_eq!(Platform::Linux.default_buttons(), WindowButtons::Left);
        assert_eq!(Platform::MacOs.default_buttons(), WindowButtons::Left);
        assert_eq!(Platform::Windows.default_buttons(), WindowButtons::Right);
        assert!(Platform::Linux.app_draws_frame());
        assert!(Platform::Windows.app_draws_frame());
        assert!(!Platform::MacOs.app_draws_frame());
        assert_eq!(
            Platform::current().default_buttons(),
            WindowButtons::platform_default()
        );
    }

    // provenance: derived from the mock's titles ("Close", "Minimise", "Full screen") and
    // egui's ViewportCommand set: maximise toggles, so its name says what a click does now.
    #[test]
    fn each_action_has_a_name_and_a_command() {
        assert_eq!(WindowAction::Close.command(false), ViewportCommand::Close);
        assert_eq!(
            WindowAction::Minimise.command(false),
            ViewportCommand::Minimized(true)
        );
        assert_eq!(
            WindowAction::Maximise.command(false),
            ViewportCommand::Maximized(true)
        );
        assert_eq!(
            WindowAction::Maximise.command(true),
            ViewportCommand::Maximized(false)
        );
        assert_eq!(WindowAction::Maximise.label(false), "Maximise");
        assert_eq!(WindowAction::Maximise.label(true), "Restore");
    }

    // provenance: derived by hand from the zone constants: a 800x600 window, 5 px edges, 12 px
    // corners: the north edge runs x 12..788, y 0..5; the south-east corner is 788..800 x 588..600.
    #[test]
    fn the_zones_are_edges_between_corners() {
        let window = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let z = zones(window);
        let find = |d: ResizeDirection| z.iter().find(|(x, ..)| *x == d).map(|(_, r, c)| (*r, *c));
        assert_eq!(
            find(ResizeDirection::North),
            Some((
                Rect::from_min_max(Pos2::new(12.0, 0.0), Pos2::new(788.0, 5.0)),
                CursorIcon::ResizeNorth
            ))
        );
        assert_eq!(
            find(ResizeDirection::SouthEast),
            Some((
                Rect::from_min_max(Pos2::new(788.0, 588.0), Pos2::new(800.0, 600.0)),
                CursorIcon::ResizeSouthEast
            ))
        );
        assert_eq!(z.len(), 8);
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests_pointer;
