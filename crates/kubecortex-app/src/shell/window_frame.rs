//! The window's own frame (Wave 22, Y4): the app has no system title bar, so it draws the window
//! buttons, moves the window by dragging empty bar space and resizes it from thin edge zones.
//!
//! Linux and Windows build the window without decorations (`main.rs`) and the app does all of it:
//! since Wave 28 the buttons are Minimise, Maximise and Close in one pill at the right end of the
//! top bar ([`right_buttons`]). macOS keeps the system's traffic lights over a full-size content
//! view, at the top left of the sidebar: the app leaves them their strip
//! ([`system_buttons_strip`]) and draws neither buttons nor resize zones.
//!
//! The top bar holds [`drag_region`] and [`right_buttons`]. The windows that have neither bar nor
//! sidebar (the lock screen, no cluster backend) start with [`title_strip`], so every window can
//! be moved, resized and closed. The app lays [`resize_zones`] over each frame.

use crate::theme::{self, Theme, icons};
use egui::{
    Align2, Area, Color32, Context, CursorIcon, FontId, Id, Order, Pos2, Rect, Response, Sense,
    Stroke, Ui, Vec2, ViewportCommand, WidgetInfo, WidgetType, viewport::ResizeDirection,
};
use kubecortex_core::WindowButtons;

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

    /// The default of the Wave 22 placement setting, kept in `Settings`. Since Wave 28 the setting
    /// moves nothing: Linux and Windows always get the pill at the right.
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

fn platform_id() -> Id {
    Id::new("window-frame-platform")
}

/// Tells the frame which platform to draw for. Until it is called, the build's own platform
/// applies; tests and the PNG examples use it to draw the macOS frame on Linux and the other way
/// round. `main.rs` never calls it.
pub fn publish_platform(ctx: &Context, platform: Platform) {
    ctx.data_mut(|d| d.insert_temp(platform_id(), platform));
}

/// The platform the frame is drawn for: the published one, else the build's.
pub fn platform(ctx: &Context) -> Platform {
    ctx.data(|d| d.get_temp::<Platform>(platform_id()))
        .unwrap_or_else(Platform::current)
}

/// Whether the window is maximised now, as the platform reports it (unknown counts as not).
fn is_maximized(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Whether the app draws its own buttons, in the pill at the right end of the bar: on Linux and
/// Windows always (Wave 28; the Wave 22 setting no longer moves them), never on macOS.
pub fn buttons_at_right(ctx: &Context) -> bool {
    platform(ctx).app_draws_frame()
}

/// The space kept right of the pill: the corner that resizes the window is no part of Close.
pub const RIGHT_INSET: f32 = CORNER;

/// Height of the strip at the top of the sidebar that macOS's own buttons sit in
/// (`.wctl{height:34px}`).
pub const SYSTEM_STRIP_H: f32 = 34.0;
/// Width the macOS buttons take from the window's left edge: no control of the app is drawn
/// under them (the old rail's width, which held them).
pub const SYSTEM_STRIP_W: f32 = 72.0;
/// One button of the pill (`.wctl-r button{width:34px;height:28px}`), the gap between two
/// (`gap:2px`), the pill's padding (`padding:3px`) and its corner radius (`border-radius:12px`).
const PILL_BUTTON: Vec2 = Vec2::new(34.0, 28.0);
const PILL_GAP: f32 = 2.0;
const PILL_PAD: f32 = 3.0;
const PILL_RADIUS: u8 = 12;
/// A button's own corner radius in the pill (`border-radius:9px`).
const PILL_BUTTON_RADIUS: u8 = 9;
/// Height of [`title_strip`].
const STRIP_H: f32 = 46.0;
/// The band at the top of every window that holds the window buttons and, in the main window,
/// the top bar with the tabs (`.topbar{min-height:46px}`, the title strip the same height; the
/// macOS buttons' 34 point strip lies inside it). Nothing floating covers it.
pub const TOP_BAND: f32 = STRIP_H;

/// The strip at the top of the sidebar where macOS draws its own buttons (Wave 28: above the
/// cluster card). It moves the window like the bar. Takes no space on Linux and Windows, whose
/// buttons are in the pill.
pub fn system_buttons_strip(ui: &mut Ui) {
    if platform(ui.ctx()).app_draws_frame() {
        return;
    }
    let (strip, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), SYSTEM_STRIP_H),
        Sense::hover(),
    );
    drag_region(ui, strip, "system-buttons");
}

/// Minimise, Maximise and Close in one rounded pill at the end of the top bar (Wave 28,
/// `.wctl-r`): the sheet colour, a soft shadow, Close bad-red on hover. Draws nothing where the
/// system draws the buttons (macOS).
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
    let size = Vec2::new(
        3.0 * PILL_BUTTON.x + 2.0 * PILL_GAP + 2.0 * PILL_PAD,
        PILL_BUTTON.y + 2.0 * PILL_PAD,
    );
    let (pill, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = &theme.palette;
    let painter = ui.painter();
    painter.add(theme.shadows.sh_2.as_shape(pill, PILL_RADIUS));
    painter.rect_filled(pill, PILL_RADIUS, p.sheet);
    // `inset 0 0 0 .5px var(--line-2)`: a hairline edge.
    painter.rect_stroke(
        pill,
        PILL_RADIUS,
        Stroke::new(0.5, p.line_2),
        egui::StrokeKind::Inside,
    );
    let mut at = pill.min + Vec2::splat(PILL_PAD);
    for (action, glyph) in items {
        let rect = Rect::from_min_size(at, PILL_BUTTON);
        at.x += PILL_BUTTON.x + PILL_GAP;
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
        (_, false) => (Color32::TRANSPARENT, p.ink),
        (WindowAction::Close, true) => (p.bad, p.on_bad),
        (WindowAction::Minimise | WindowAction::Maximise, true) => (p.sheet_3, p.ink),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, PILL_BUTTON_RADIUS, fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(15.0),
        ink,
    );
    response.on_hover_text(label).clicked()
}

/// The strip at the top of a window that has neither sidebar nor bar (the lock screen, no
/// cluster backend): it moves the window and holds the pill (Linux, Windows) or leaves the left
/// end to the system's buttons (macOS).
pub fn title_strip(ui: &mut Ui, theme: &Theme) {
    egui::Panel::top("window-title-strip")
        .exact_size(STRIP_H)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(theme.palette.chrome))
        .show(ui, |ui| {
            let full = ui.max_rect();
            drag_region(ui, full, "title-strip");
            let buttons = full.shrink2(Vec2::new(RIGHT_INSET, 6.0));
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
    if response.double_clicked() && platform(ui.ctx()).app_draws_frame() {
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
    if !platform(ctx).app_draws_frame() {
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
