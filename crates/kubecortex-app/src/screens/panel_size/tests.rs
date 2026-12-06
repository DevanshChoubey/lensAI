//! The resizable panel's width. provenance: derived from the owner's request of 2026-11-30
//! ("panels ... always expandable ... stretchable to 80 percent") and the mock's drag rule
//! (design/mock/index.html, `mousemove`: at least 320, at most 80% of the content width).

use super::{is_expanded, set_expanded, width};
use crate::screens::side_pane::MIN_WIDTH;

#[test]
fn a_width_beyond_eighty_percent_is_drawn_at_eighty_percent() {
    let ctx = egui::Context::default();
    ctx.data_mut(|d| d.insert_temp(super::width_id("p"), 5000.0_f32));
    // 80% of 1000 is 800.
    assert!((width(&ctx, "p", 390.0, 1000.0) - 800.0).abs() < 0.01);
}

#[test]
fn the_default_is_kept_inside_the_limits_and_the_minimum_holds() {
    let ctx = egui::Context::default();
    assert!((width(&ctx, "p", 390.0, 1000.0) - 390.0).abs() < 0.01);
    ctx.data_mut(|d| d.insert_temp(super::width_id("p"), 10.0_f32));
    assert!((width(&ctx, "p", 390.0, 1000.0) - MIN_WIDTH).abs() < 0.01);
}

#[test]
fn expanding_takes_eighty_percent_and_collapsing_returns_to_the_set_width() {
    let ctx = egui::Context::default();
    set_expanded(&ctx, "p", true);
    assert!(is_expanded(&ctx, "p"));
    assert!((width(&ctx, "p", 390.0, 1000.0) - 800.0).abs() < 0.01);
    set_expanded(&ctx, "p", false);
    assert!((width(&ctx, "p", 390.0, 1000.0) - 390.0).abs() < 0.01);
}

mod assistant {
    use crate::app::tests::{harness_sized, has_label, wait_until};
    use egui_kittest::kittest::Queryable;
    use kubecortex_api::FixtureBackend;

    use crate::app::App;
    use egui_kittest::Harness;
    type H = Harness<'static, App>;

    const WINDOW: f32 = 1440.0;

    fn open() -> H {
        let (mut h, _clock) = harness_sized(FixtureBackend::demo(), egui::vec2(WINDOW, 900.0));
        wait_until(&mut h, "the context list", |h| {
            has_label(h, "Pick a context")
        });
        h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
        wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::I);
        wait_until(&mut h, "the panel", |h| has_label(h, "Resize the panel"));
        h.run_steps(3);
        h
    }

    #[expect(clippy::float_arithmetic, reason = "test geometry")]
    fn panel_width(h: &H) -> f32 {
        WINDOW - h.get_by_label("Resize the panel").rect().center().x
    }

    fn drag_edge_to(h: &mut H, x: f32) {
        let grip = h.get_by_label("Resize the panel").rect().center();
        h.hover_at(grip);
        h.drag_at(grip);
        h.event(egui::Event::PointerMoved(egui::pos2(x, grip.y)));
        h.run_steps(2);
        h.drop_at(egui::pos2(x, grip.y));
        h.run_steps(2);
    }

    #[test]
    fn dragging_the_edge_resizes_the_assistant_panel_and_clamps_at_eighty_percent() {
        // derived: owner request 2026-11-30, "panels ... always expandable ... stretchable to 80
        // percent": the Assistant panel has a handle on its inner edge; a drag to the far left
        // clamps to 80% of the content width, which is more than the old 720 point cap and no
        // more than 80% of the window.
        let mut h = open();
        let before = panel_width(&h);
        // The default is 390 wide; what is measured past it is the margin right of the panel.
        let margin = before - 390.0;
        drag_edge_to(&mut h, WINDOW - before - 120.0);
        let wider = panel_width(&h);
        assert!(wider > before + 100.0, "{before} -> {wider}");
        drag_edge_to(&mut h, 0.0);
        let widest = panel_width(&h);
        assert!(widest > 720.0, "{widest}");
        assert!(widest <= WINDOW * 0.8 + 1.0, "{widest}");
        // Far to the right: never below the minimum.
        drag_edge_to(&mut h, WINDOW);
        assert!(
            (panel_width(&h) - margin - 320.0).abs() < 2.0,
            "{}",
            panel_width(&h)
        );
    }

    #[test]
    fn expand_and_collapse_buttons_take_eighty_percent_and_go_back() {
        // derived: owner request 2026-11-30: where the side pane has an expand control, the
        // assistant panel has the same.
        let mut h = open();
        let before = panel_width(&h);
        h.get_by_label("Expand").click();
        h.run_steps(3);
        let wide = panel_width(&h);
        assert!(wide > 720.0 && wide <= WINDOW * 0.8 + 1.0, "{wide}");
        h.get_by_label("Collapse").click();
        h.run_steps(3);
        assert!((panel_width(&h) - before).abs() < 2.0);
    }
}
