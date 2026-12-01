//! The window's own frame (Wave 22, Y4): the app has no system title bar, so it draws the window
//! buttons, moves the window by dragging empty bar space and resizes it from thin edge zones.
//!
//! Linux and Windows build the window without decorations (`main.rs`) and the app does all of it.
//! macOS keeps the system's traffic lights over a full-size content view: the left dots are not
//! drawn there, but their space stays, and the right buttons and resize zones are not drawn.
//!
//! The later top-bar agent calls, once per frame (see the report for the order):
//! - [`right_buttons`] at the right end of the bar (draws nothing unless the setting says Right);
//! - [`drag_region`] on the bar's rect, *before* the tabs and buttons are drawn, so they sit above
//!   it and only empty space moves the window;
//! - [`publish_buttons`] with the saved setting, so the rail and the bar agree;
//! - [`resize_zones`] is called by `main.rs` after every frame; nothing to wire.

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

/// Height of the strip at the top of the rail that holds the dots (`.wctl{height:34px}`).
pub const DOTS_STRIP_H: f32 = 34.0;
/// Diameter of one dot.
const DOT: f32 = 12.0;
/// Gap between dots.
const DOT_GAP: f32 = 8.0;
/// Size of the round buttons at the end of the bar.
const BUTTON: f32 = 30.0;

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
    for (index, (action, color, glyph)) in dots.into_iter().enumerate() {
        let x = left + index as f32 * (DOT + DOT_GAP);
        let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::splat(DOT));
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
    if !Platform::current().app_draws_frame() || buttons(ui.ctx()) != WindowButtons::Right {
        return;
    }
    let p = &theme.palette;
    let maximized = is_maximized(ui.ctx());
    ui.add_space(4.0);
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
    let mut clicked = None;
    for (action, glyph) in items {
        let label = action.label(maximized);
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let hovered = response.hovered();
        let (fill, ink) = match (action, hovered) {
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
        if response.on_hover_text(label).clicked() {
            clicked = Some(action);
        }
    }
    if let Some(action) = clicked {
        ui.ctx().send_viewport_cmd(action.command(maximized));
    }
}

/// Makes `rect` move the window: dragging it sends `StartDrag`, a double click maximises or
/// restores. Call it before drawing the controls inside `rect`, so they sit on top and only
/// empty space is the handle. Does nothing where the system draws the frame (macOS moves the
/// window by its own title bar area). The pointer stays the arrow over it.
pub fn drag_region(ui: &mut Ui, rect: Rect, id_salt: &'static str) -> Response {
    let id = ui.id().with(("window-drag-region", id_salt));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    theme::keep_arrow(ui.ctx(), id);
    if !Platform::current().app_draws_frame() {
        return response;
    }
    if response.double_clicked() {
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
/// nothing while the window is maximised or full screen. `main.rs` calls it after every frame.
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
    use egui::{Event, Modifiers, PointerButton, ViewportId};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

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

    fn commands(harness: &Harness<'_, ()>) -> Vec<ViewportCommand> {
        harness
            .output()
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    }

    fn press(harness: &Harness<'_, ()>, at: Pos2) {
        harness.hover_at(at);
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn rail_harness(buttons: Option<WindowButtons>) -> Harness<'static, ()> {
        let theme = Theme::light();
        let mut harness = Harness::builder()
            .with_size(Vec2::new(72.0, 200.0))
            .build_ui(move |ui| {
                if let Some(b) = buttons {
                    publish_buttons(ui.ctx(), b);
                }
                rail_dots(ui);
                let _ = &theme;
            });
        harness.run();
        harness
    }

    // provenance: derived from Wave 22 Y4: three dots, each with a name; clicking one asks the
    // window to close, minimise or maximise. Read from egui's viewport output of that frame.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn clicking_a_dot_sends_its_command() {
        for (name, command) in [
            ("Close", ViewportCommand::Close),
            ("Minimise", ViewportCommand::Minimized(true)),
            ("Maximise", ViewportCommand::Maximized(true)),
        ] {
            let mut harness = rail_harness(Some(WindowButtons::Left));
            harness.get_by_label(name).click();
            harness.step();
            assert_eq!(commands(&harness), vec![command], "{name}");
        }
    }

    // provenance: derived from Wave 22 Y4: "Right" puts the three buttons at the end of the bar
    // and leaves the rail without dots; the rail's strip is then not taken.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_rail_has_no_dots_when_the_buttons_are_set_to_the_right() {
        let harness = rail_harness(Some(WindowButtons::Right));
        assert!(harness.query_by_label("Close").is_none());
        assert!(harness.query_by_label("Minimise").is_none());
    }

    #[cfg(not(target_os = "macos"))]
    fn right_harness(buttons: WindowButtons) -> Harness<'static, ()> {
        let theme = Theme::light();
        let mut harness = Harness::builder()
            .with_size(Vec2::new(300.0, 60.0))
            .build_ui(move |ui| {
                publish_buttons(ui.ctx(), buttons);
                ui.horizontal(|ui| right_buttons(ui, &theme));
            });
        harness.run();
        harness
    }

    // provenance: derived from Wave 22 Y4 (mock `.wctl-r`): minimise, maximise and close as
    // round 30 px buttons; each click sends its command.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn clicking_a_right_button_sends_its_command_and_each_is_30_px() {
        for (name, command) in [
            ("Close", ViewportCommand::Close),
            ("Minimise", ViewportCommand::Minimized(true)),
            ("Maximise", ViewportCommand::Maximized(true)),
        ] {
            let mut harness = right_harness(WindowButtons::Right);
            let node = harness.get_by_label(name);
            let bounds = node.accesskit_node().raw_bounds().expect("bounds");
            assert!(((bounds.x1 - bounds.x0) - 30.0).abs() < 0.5, "{name}");
            node.click();
            harness.step();
            assert_eq!(commands(&harness), vec![command], "{name}");
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn no_right_buttons_when_the_buttons_are_set_to_the_left() {
        let harness = right_harness(WindowButtons::Left);
        assert!(harness.query_by_label("Close").is_none());
    }

    // provenance: derived from Wave 22 Y4: empty bar space moves the window (drag) and a double
    // click maximises. The region is 100x30 at the origin.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn dragging_the_bar_moves_the_window_and_a_double_click_maximises() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(200.0, 60.0))
            .build_ui(|ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 30.0));
                drag_region(ui, rect, "bar");
            });
        harness.run();
        let at = Pos2::new(50.0, 15.0);
        harness.hover_at(at);
        harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        harness.step();
        harness.event(Event::PointerMoved(Pos2::new(60.0, 20.0)));
        harness.step();
        assert!(commands(&harness).contains(&ViewportCommand::StartDrag));

        let mut harness = Harness::builder()
            .with_step_dt(0.05)
            .with_size(Vec2::new(200.0, 60.0))
            .build_ui(|ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 30.0));
                drag_region(ui, rect, "bar");
            });
        harness.run();
        harness.hover_at(at);
        harness.run();
        // Two clicks on consecutive frames, 50 ms apart (egui's double click window is 300 ms).
        for _ in 0..2 {
            press(&harness, at);
            harness.step();
        }
        let seen = commands(&harness);
        assert!(seen.contains(&ViewportCommand::Maximized(true)), "{seen:?}");
    }

    // provenance: derived from Wave 22 Y4: a press on an edge or corner zone asks the window to
    // resize that way, and the pointer shows the matching resize cursor. 400x300 window.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn pressing_an_edge_or_corner_zone_begins_a_resize_with_its_cursor() {
        for (at, direction, cursor) in [
            (
                Pos2::new(200.0, 2.0),
                ResizeDirection::North,
                CursorIcon::ResizeNorth,
            ),
            (
                Pos2::new(397.0, 150.0),
                ResizeDirection::East,
                CursorIcon::ResizeEast,
            ),
            (
                Pos2::new(2.0, 297.0),
                ResizeDirection::SouthWest,
                CursorIcon::ResizeSouthWest,
            ),
            (
                Pos2::new(395.0, 295.0),
                ResizeDirection::SouthEast,
                CursorIcon::ResizeSouthEast,
            ),
        ] {
            let mut harness = Harness::builder()
                .with_size(Vec2::new(400.0, 300.0))
                .build_ui(|ui| resize_zones(ui.ctx()));
            harness.run();
            harness.hover_at(at);
            harness.run();
            assert_eq!(harness.output().platform_output.cursor_icon, cursor);
            harness.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            });
            harness.step();
            assert!(
                commands(&harness).contains(&ViewportCommand::BeginResize(direction)),
                "{direction:?}"
            );
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_middle_of_the_window_has_no_resize_zone() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(400.0, 300.0))
            .build_ui(|ui| resize_zones(ui.ctx()));
        harness.run();
        harness.hover_at(Pos2::new(200.0, 150.0));
        harness.run();
        assert_eq!(
            harness.output().platform_output.cursor_icon,
            CursorIcon::Default
        );
    }
}
