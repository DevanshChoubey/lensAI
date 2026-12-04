//! The shared checkbox (the owner's request of 2026-12-05: the square box of the namespace list in
//! every place). Expected values are derived from that request and from WAI-ARIA's checkbox
//! states (true, false, mixed).

use super::{Mark, SIDE, tick, tick_bare};
use crate::theme::Theme;
use egui::accesskit::{Role, Toggled};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};

struct State {
    mark: Mark,
    enabled: bool,
    clicks: usize,
}

fn harness(mark: Mark, enabled: bool, words: bool) -> Harness<'static, State> {
    let state = State {
        mark,
        enabled,
        clicks: 0,
    };
    let mut h = Harness::new_ui_state(
        move |ui, s: &mut State| {
            let p = Theme::light().palette;
            let clicked = ui
                .add_enabled_ui(s.enabled, |ui| {
                    if words {
                        tick(ui, &p, s.mark, "Compact rows")
                    } else {
                        tick_bare(ui, &p, s.mark, "Compact rows")
                    }
                })
                .inner;
            s.clicks += usize::from(clicked);
        },
        state,
    );
    h.run();
    h
}

#[test]
fn it_is_read_out_as_a_checkbox_in_its_state() {
    for (mark, says) in [
        (Mark::Off, Toggled::False),
        (Mark::On, Toggled::True),
        (Mark::Part, Toggled::Mixed),
    ] {
        let h = harness(mark, true, false);
        let node = h.get_by_role_and_label(Role::CheckBox, "Compact rows");
        assert_eq!(node.accesskit_node().toggled(), Some(says), "{mark:?}");
    }
}

#[test]
fn the_box_the_words_and_the_space_key_all_click_it() {
    let mut h = harness(Mark::Off, true, true);
    let rect = h.get_by_label("Compact rows").rect();
    for at in [rect.left_center(), rect.right_center()] {
        let inwards = (rect.center() - at).normalized() * 3.0;
        for pressed in [true, false] {
            h.event(egui::Event::PointerMoved(at + inwards));
            h.event(egui::Event::PointerButton {
                pos: at + inwards,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run();
    }
    assert_eq!(h.state().clicks, 2);
    h.get_by_label("Compact rows").focus();
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    assert_eq!(h.state().clicks, 3);
}

#[test]
fn a_disabled_one_does_nothing() {
    let mut h = harness(Mark::On, false, true);
    h.get_by_label("Compact rows").click();
    h.run();
    assert_eq!(h.state().clicks, 0);
}

#[test]
fn without_words_it_is_still_as_easy_to_hit_as_a_button() {
    // derived: the height of a control (`Spacing::control_height`), which egui's own box had.
    let h = harness(Mark::Off, true, false);
    let rect = h.get_by_label("Compact rows").rect();
    let control = h.ctx.global_style().spacing.interact_size.y;
    assert!(rect.width() >= control && rect.height() >= control && control >= SIDE);
}
