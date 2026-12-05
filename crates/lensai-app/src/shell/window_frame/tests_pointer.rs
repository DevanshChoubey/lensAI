//! The window frame driven with a pointer. macOS draws its own frame, so this is not built there.

use super::*;
use egui::{Event, Modifiers, PointerButton, ViewportId};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

fn commands(harness: &Harness<'_, ()>) -> Vec<ViewportCommand> {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or_else(Vec::new, |v| v.commands.clone())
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

/// The top of a sidebar 72 px wide drawn for `platform`, with a label under the strip.
fn strip_harness(platform: Platform) -> Harness<'static, ()> {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(72.0, 200.0))
        .build_ui(move |ui| {
            publish_platform(ui.ctx(), platform);
            system_buttons_strip(ui);
            ui.label("card");
        });
    harness.run();
    harness
}

// Changed in Wave 28 (was `clicking_a_dot_sends_its_command`, the rail's three dots).
// derived: Wave 28 mock, owner approved 2026-12-06: the rail and its dots are gone; macOS keeps the
// system's own buttons at the top left of the sidebar, so the app draws none there and leaves
// their 34 px strip (`.nav .wctl`) free above the card.
#[test]
fn on_macos_the_sidebar_top_is_left_to_the_system_buttons() {
    let harness = strip_harness(Platform::MacOs);
    for name in ["Close", "Minimise", "Maximise"] {
        assert!(harness.query_by_label(name).is_none(), "{name}");
    }
    assert!(harness.get_by_label("card").rect().top() >= SYSTEM_STRIP_H);
}

// Changed in Wave 28 (was `the_rail_has_no_dots_when_the_buttons_are_set_to_the_right`).
// derived: Wave 28 mock, owner approved 2026-12-06: Linux and Windows draw their buttons in the
// pill at the right, so the sidebar's top takes no strip and draws no button.
#[test]
fn on_linux_and_windows_the_sidebar_top_takes_no_strip() {
    for platform in [Platform::Linux, Platform::Windows] {
        let harness = strip_harness(platform);
        assert!(harness.query_by_label("Close").is_none(), "{platform:?}");
        assert!(
            harness.get_by_label("card").rect().top() < SYSTEM_STRIP_H,
            "{platform:?}"
        );
    }
}

fn right_harness(platform: Platform) -> Harness<'static, ()> {
    let theme = Theme::light();
    let mut harness = Harness::builder()
        .with_size(Vec2::new(300.0, 60.0))
        .build_ui(move |ui| {
            publish_platform(ui.ctx(), platform);
            ui.horizontal(|ui| right_buttons(ui, &theme));
        });
    harness.run();
    harness
}

// provenance: derived from Wave 22 Y4: each click sends its command. Changed in Wave 28 (the size
// was 30 px round buttons, `.wctl-r button{width:30px;height:30px}`): derived: Wave 28 mock, owner
// approved 2026-12-06, `body.w28 .wctl-r button{width:34px;height:28px}` in one pill.
#[test]
fn clicking_a_pill_button_sends_its_command_and_each_is_34_by_28() {
    for (name, command) in [
        ("Close", ViewportCommand::Close),
        ("Minimise", ViewportCommand::Minimized(true)),
        ("Maximise", ViewportCommand::Maximized(true)),
    ] {
        let mut harness = right_harness(Platform::Linux);
        let node = harness.get_by_label(name);
        let bounds = node.accesskit_node().raw_bounds().expect("bounds");
        assert!(((bounds.x1 - bounds.x0) - 34.0).abs() < 0.5, "{name}");
        assert!(((bounds.y1 - bounds.y0) - 28.0).abs() < 0.5, "{name}");
        node.click();
        harness.step();
        assert_eq!(commands(&harness), vec![command], "{name}");
    }
}

// Changed in Wave 28 (was `no_right_buttons_when_the_buttons_are_set_to_the_left`): the setting no
// longer moves the buttons. derived: Wave 28 mock, owner approved 2026-12-06: only macOS, whose
// system draws its own buttons, has no pill.
#[test]
fn no_pill_on_macos() {
    let harness = right_harness(Platform::MacOs);
    assert!(harness.query_by_label("Close").is_none());
}

// provenance: derived from Wave 22 Y4: empty bar space moves the window (drag) and a double
// click maximises. The region is 100x30 at the origin.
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
