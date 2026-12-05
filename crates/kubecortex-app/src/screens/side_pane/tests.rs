//! The object side pane driven through the whole app (Deployments and Pods over the demo
//! fixtures), and its width rules.
//!
//! provenance: derived from the owner's feedback ("when we click on a pod a right pane should
//! open in single click and double click should expand that pane; currently only double click
//! works; the right pane should be expandable") and from the mock's states and rules
//! (`design/mock/NOTES.md`, "Object side pane": click opens, double click or the expand button
//! expands, the collapse button returns, Esc steps back one mode and then closes, arrows move
//! the selection and the pane follows, Enter expands, the grip resizes between 320 and 720 px and
//! at most 60% of the split, the width is kept for the session).

use super::{MAX_SHARE, MIN_WIDTH, clamp_width, dragged_width};
use crate::app::App;
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// staging-eu of the demo with the Deployments list on screen.
fn deployments() -> H {
    deployments_in(WIDE)
}

/// The same in a window of `size` points.
fn deployments_in(size: egui::Vec2) -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, size);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Deployments")
        .next()
        .expect("a Deployments entry")
        .click();
    wait_until(&mut h, "live deployments", |h| {
        has_label(h, "Live, watching 6 deployments")
    });
    // The harness steps frames a second apart: a double click needs a wider window than egui's
    // 300 ms, and the click on the sidebar must age out first.
    h.run_steps(16);
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    h
}

/// A primary click at `pos`, without lifting the pointer off the window afterwards.
fn click_at(h: &H, pos: egui::Pos2) {
    h.hover_at(pos);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

fn pane_open(h: &H) -> bool {
    h.query_by_label("Close deployment").is_some()
}

fn expanded(h: &H) -> bool {
    h.query_by_label("Collapse").is_some()
}

#[test]
fn a_single_click_opens_the_pane_with_that_row_and_keeps_the_list() {
    let mut h = deployments();
    assert!(!pane_open(&h));
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    assert!(pane_open(&h));
    h.get_by_label_contains("Deployment in");
    h.get_by_label("Expand");
    // The list is still there beside it (its other rows are drawn).
    h.get_by_label("edge-proxy");
    // Another row's click moves the pane to it.
    h.get_by_label("edge-proxy").click();
    h.run_steps(3);
    assert!(
        h.query_all_by_label_contains("edge-proxy").count() >= 2,
        "named in its row and in the pane"
    );
    assert!(pane_open(&h) && !expanded(&h));
}

#[test]
fn a_double_click_expands_the_pane() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.step();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    assert!(expanded(&h));
    assert!(h.query_by_label("edge-proxy").is_none(), "the list is gone");
}

#[test]
fn a_double_click_on_a_cell_the_pane_will_cover_still_expands() {
    // derived: the first click opens the pane over the row's right-most cells, so the second
    // click lands on the pane, where the table never sees it; the container must still expand.
    let mut h = deployments();
    let age = h.get_by_label("90d").rect().center();
    // Two frames apart: a frame draws the pane the click chose, the next one has it on screen.
    // Let the sidebar click age out of egui's triple-click window (twice the delay) first.
    h.run_steps(60);
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 5.0);
    click_at(&h, age);
    h.run_steps(2);
    assert!(pane_open(&h) && !expanded(&h), "the first click opened it");
    click_at(&h, age);
    h.run_steps(3);
    assert!(expanded(&h));
}

#[test]
fn the_expand_and_collapse_buttons_switch_between_pane_and_page() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    h.get_by_label("Expand").click();
    h.run_steps(3);
    assert!(expanded(&h));
    h.get_by_label("Collapse").click();
    h.run_steps(3);
    assert!(pane_open(&h) && !expanded(&h));
    h.get_by_label("edge-proxy");
    h.get_by_label("Close deployment").click();
    h.run_steps(3);
    assert!(!pane_open(&h));
}

#[test]
fn escape_steps_back_from_the_page_to_the_pane_and_then_closes() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(expanded(&h));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(pane_open(&h) && !expanded(&h));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!pane_open(&h));
}

#[test]
fn the_arrows_move_the_selection_and_the_pane_follows() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    let shown = |h: &H| h.query_all_by_label_contains("on staging-eu").count();
    let before = shown(&h);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(3);
    // The pane is still open, now for checkout-api (the next row in namespace-then-name order).
    assert!(pane_open(&h));
    assert!(
        h.query_all_by_label_contains("checkout-api").count() >= 2,
        "named in its row and in the pane"
    );
    assert_eq!(shown(&h), before);
}

/// The width the pane was dragged to.
fn stored_width(ctx: &egui::Context) -> f32 {
    dragged_width(ctx).expect("a dragged width")
}

/// How wide the open pane is drawn: from its handle to 8 points right of its close button.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn drawn_width(h: &H) -> f32 {
    let right = h.get_by_label("Close deployment").rect().right() + 8.0;
    right - h.get_by_label("Resize the pane").rect().center().x
}

// provenance: derived from the owner's request 2026-12-05: the right pane "should open at about
// 50%" of the screen; "today it opens at about 20%" (380 of 1920 points). In smaller windows the
// shares are the approved mock's (`design/mock-shots-w25`, measured from the pane's left rule to the
// sheet's right edge): 48% of 1440 and 41% of 1280 points, rounded.
// Changed in Wave 28: derived: Wave 28 mock, owner approved 2026-12-06: the 72 px rail is gone, so
// the sheet is 72 wider. The mock's rule `max(50%, min(50vw, 100% - 440px))` over the W25 shots
// gives the sheet as 0.41 * 1280 + 440 = 965 at 1280 (1280 - 304 - 11); without the rail it is
// 1280 - 232 - 11 = 1037, so min(640, 1037 - 440 = 597) = 597, 46.6% of 1280; at 1440 it is
// 1440 - 232 - 11 = 1197, min(720, 757) = 720, 50.0%.
#[test]
fn the_pane_opens_at_about_half_the_window_whatever_its_size() {
    for (window, wanted) in [
        (1280.0, 46.6),
        (1440.0, 50.0),
        (1920.0, 50.0),
        (2560.0, 50.0),
    ] {
        let mut h = deployments_in(egui::vec2(window, 900.0));
        h.get_by_label("cart-worker").click();
        h.run_steps(3);
        let share = drawn_width(&h) / window * 100.0;
        assert!((share - wanted).abs() < 0.5, "{share}% of {window}");
    }
}

// derived: the owner's request: a width that was only the default must not keep the new default
// from showing. A press on the handle that moves nothing is not a resize.
#[test]
fn a_press_on_the_handle_without_a_move_keeps_the_default() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    let grip = h.get_by_label("Resize the pane").rect().center();
    h.hover_at(grip);
    h.drag_at(grip);
    h.run_steps(2);
    h.drop_at(grip);
    h.run_steps(2);
    assert_eq!(dragged_width(&h.ctx), None);
}

#[test]
fn dragging_the_edge_resizes_and_clamps_and_the_width_is_kept() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    assert_eq!(dragged_width(&h.ctx), None);
    let default = drawn_width(&h);
    let grip = h.get_by_label("Resize the pane").rect().center();
    let drag_to = |h: &H, x: f32| {
        h.hover_at(grip);
        h.drag_at(grip);
        h.event(egui::Event::PointerMoved(egui::pos2(x, grip.y)));
    };
    // Far to the left: wider, but never past the maximum.
    drag_to(&h, 0.0);
    h.run_steps(2);
    h.drop_at(egui::pos2(0.0, grip.y));
    h.run_steps(2);
    assert!(stored_width(&h.ctx) <= 1440.0 * MAX_SHARE);
    assert!(stored_width(&h.ctx) > default);
    // Far to the right: narrower, but never below the minimum.
    let grip = h.get_by_label("Resize the pane").rect().center();
    h.hover_at(grip);
    h.drag_at(grip);
    h.event(egui::Event::PointerMoved(egui::pos2(1430.0, grip.y)));
    h.run_steps(2);
    h.drop_at(egui::pos2(1430.0, grip.y));
    h.run_steps(2);
    assert!((stored_width(&h.ctx) - MIN_WIDTH).abs() < f32::EPSILON);
    // Closing and opening again keeps it.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_label("edge-proxy").click();
    h.run_steps(3);
    assert!((stored_width(&h.ctx) - MIN_WIDTH).abs() < f32::EPSILON);
}

#[test]
fn the_width_is_clamped_on_use_to_the_minimum_and_to_eighty_percent_of_the_room() {
    // derived: owner request 2026-11-30, "stretchable to 80 percent": a drag beyond 80% of the
    // room clamps to 80% (1600 of 2000), with no fixed pixel cap.
    assert!((clamp_width(5000.0, 2000.0) - 1600.0).abs() < 0.01);
    assert!((clamp_width(10.0, 2000.0) - MIN_WIDTH).abs() < f32::EPSILON);
    // 80% of 800 is 640: a 700 wide pane is drawn 640 wide.
    assert!((clamp_width(700.0, 800.0) - 640.0).abs() < 0.01);
    // A room too small for the minimum still gets the minimum (the narrow rule hides the list).
    assert!((clamp_width(400.0, 400.0) - MIN_WIDTH).abs() < f32::EPSILON);
}

#[test]
fn a_row_button_acts_on_its_row_and_does_not_open_the_pane() {
    // derived: the mock's rule that a click on a control inside a row (its checkbox) is not a row
    // click; here the row's Restart button, the egui list's control column.
    let mut h = deployments();
    h.get_by_label("Restart cart-worker").click();
    wait_until(&mut h, "the confirmation", |h| {
        has_label(h, "Restart deployment?")
    });
    assert!(!pane_open(&h));
}

#[test]
fn a_context_switch_closes_the_pane() {
    let mut h = deployments();
    h.get_by_label("cart-worker").click();
    h.run_steps(3);
    assert!(pane_open(&h));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    // Changed in Wave 28 (the rail's tile said it); derived: Wave 28 mock, owner approved
    // 2026-12-06: the switcher's row says it.
    crate::app::tests::wait_ring(&mut h, "kind-dev", "live");
    h.run_steps(3);
    assert!(!pane_open(&h));
}

const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";

fn pods() -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h.run_steps(16);
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    h
}

#[test]
fn a_single_click_on_a_pod_opens_its_pane_beside_the_list_with_four_tabs() {
    // derived: the owner's feedback (a pod click opens the right pane) and the mock's pod pane:
    // header, actions and the tabs Overview, YAML, Events, Logs.
    let mut h = pods();
    assert_eq!(h.state().open_detail(), None);
    h.get_by_label(GATEWAY).click();
    wait_until(&mut h, "the pane", |h| has_label(h, "Close pod"));
    assert_eq!(h.state().open_detail(), Some(("payments", GATEWAY)));
    for tab in ["Overview", "YAML", "Events", "Logs"] {
        h.get_by_label(&format!("{tab} tab"));
    }
    assert!(h.query_by_label("Expand").is_some());
    assert!(
        h.query_by_label("Live, watching 17 pods").is_some(),
        "the list is still on screen"
    );
}

#[test]
fn a_double_click_on_a_pod_expands_and_the_collapse_button_returns() {
    let mut h = pods();
    h.get_by_label(GATEWAY).click();
    h.step();
    h.get_by_label(GATEWAY).click();
    wait_until(&mut h, "the page", |h| {
        h.query_by_label("Collapse").is_some()
    });
    assert!(h.query_by_label("Live, watching 17 pods").is_none());
    h.get_by_label("Collapse").click();
    wait_until(&mut h, "the pane", |h| h.query_by_label("Expand").is_some());
    assert_eq!(h.state().open_detail(), Some(("payments", GATEWAY)));
}

#[test]
fn the_down_arrow_on_pods_moves_the_pane_to_the_next_pod() {
    let mut h = pods();
    h.get_by_label(GATEWAY).click();
    wait_until(&mut h, "the pane", |h| has_label(h, "Close pod"));
    let first = h.state().open_detail().map(|(_, name)| name.to_owned());
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(5);
    let second = h.state().open_detail().map(|(_, name)| name.to_owned());
    assert!(second.is_some());
    assert_ne!(first, second, "the pane followed the selection");
    h.get_by_label("Close pod");
}

const OTHER: &str = "payments-gateway-66b4d7c8f-x2v9p";

fn ticked(h: &H, name: &str) -> bool {
    h.get_by_label(&format!("Select {name}"))
        .accesskit_node()
        .toggled()
        == Some(egui::accesskit::Toggled::True)
}

// derived: design/mock/NOTES.md, Pods checkboxes: ticking a box neither selects the row nor opens
// the pane; Delete selected appears once a pod is ticked (Wave 19, U10).
#[test]
fn ticking_a_pod_does_not_open_the_pane_and_enables_delete_selected() {
    let mut h = pods();
    // Wave 19, U10: Delete selected is not drawn until a pod is ticked (was: drawn off).
    assert!(h.query_by_label("Delete selected").is_none());
    h.get_by_label(&format!("Select {GATEWAY}")).click();
    h.run_steps(4);
    assert!(ticked(&h, GATEWAY));
    assert_eq!(h.state().open_detail(), None);
    assert!(
        !h.get_by_label("Delete selected")
            .accesskit_node()
            .is_disabled()
    );
}

// derived: the mock's `podChkAll`.
#[test]
fn the_header_box_selects_every_pod_and_clears_them() {
    let mut h = pods();
    h.get_by_label("Select all").click();
    h.run_steps(4);
    assert!(ticked(&h, GATEWAY) && ticked(&h, OTHER));
    h.get_by_label("Select all").click();
    h.run_steps(4);
    assert!(!ticked(&h, GATEWAY) && !ticked(&h, OTHER));
}

// derived: rule A4 and the mock's `bulk-delete`: every ticked pod gets the normal confirmation
// naming it; Cancel stops the rest and leaves the unconfirmed pods ticked.
#[test]
fn delete_selected_asks_per_pod_and_cancel_stops_the_rest() {
    let mut h = pods();
    h.get_by_label(&format!("Select {GATEWAY}")).click();
    h.get_by_label(&format!("Select {OTHER}")).click();
    h.run_steps(4);
    h.get_by_label("Delete selected").click();
    wait_until(&mut h, "the first confirmation", |h| {
        has_label(h, "Delete pod?")
    });
    let effect = |name: &str| format!("Deletes pod {name} in payments on staging-eu.");
    wait_until(&mut h, "its effect", |h| {
        has_label(h, &effect(GATEWAY)) || has_label(h, &effect(OTHER))
    });
    h.get_by_label_contains("Cancel").click();
    h.run_steps(6);
    assert!(!has_label(&h, "Delete pod?"), "no second confirmation");
    assert!(ticked(&h, GATEWAY) && ticked(&h, OTHER));
    assert_eq!(h.state().open_detail(), None);
}

// derived: the mock's Columns popover (`colToggle`): Node and Age can be turned off and on.
#[test]
fn the_columns_button_hides_and_shows_an_optional_column() {
    let mut h = pods();
    let nodes = |h: &H| h.query_all_by_label("Node").count();
    assert_eq!(nodes(&h), 1, "the Node header");
    h.get_by_label("Columns").click();
    h.run_steps(3);
    assert_eq!(nodes(&h), 2, "the header and the popover entry");
    h.get_all_by_label("Node")
        .last()
        .expect("the popover entry")
        .click();
    h.run_steps(4);
    assert_eq!(nodes(&h), 1, "only the popover entry is left");
    h.get_by_label("Node").click();
    h.run_steps(4);
    assert_eq!(nodes(&h), 2, "the column is back");
}
