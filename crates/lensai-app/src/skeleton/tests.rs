//! Unit tests for the skeleton module's decisions (Wave 18).
//! provenance: derived from `docs/plans/wave-18.md` (label after 2 s, amber from 15 s, repaint
//! 33 ms in full motion and 100 ms in the pulse, none when no skeleton is visible).

use super::*;
use std::time::Duration;

#[test]
fn label_state_is_hidden_then_reading_then_slow() {
    assert_eq!(label_state(Duration::from_millis(1999)), LabelState::Hidden);
    assert_eq!(
        label_state(Duration::from_secs(2)),
        LabelState::Reading { seconds: 2 }
    );
    assert_eq!(
        label_state(Duration::from_millis(14_999)),
        LabelState::Reading { seconds: 14 }
    );
    assert_eq!(
        label_state(Duration::from_secs(15)),
        LabelState::Slow { seconds: 15 }
    );
}

#[test]
fn label_text_names_the_thing_the_context_and_the_seconds() {
    assert_eq!(label_text("pods", "lab", &LabelState::Hidden), None);
    assert_eq!(
        label_text("pods", "lab", &LabelState::Reading { seconds: 4 }).as_deref(),
        Some("Reading pods from lab\u{2026} 4 s")
    );
    assert_eq!(
        label_text("pods", "lab", &LabelState::Slow { seconds: 16 }).as_deref(),
        Some("Reading pods from lab\u{2026} 16 s. No answer from the API server yet")
    );
}

#[test]
fn a_frame_with_no_skeleton_asks_for_no_repaint() {
    let ctx = Context::default();
    begin_frame(&ctx, UNIX_EPOCH, false);
    assert_eq!(requested_repaint(&ctx), None);
}

#[test]
fn a_visible_skeleton_asks_33_ms_in_full_motion_and_100_ms_in_the_pulse() {
    let ctx = Context::default();
    begin_frame(&ctx, UNIX_EPOCH, false);
    note_visible(&ctx);
    note_visible(&ctx);
    assert_eq!(requested_repaint(&ctx), Some(Duration::from_millis(33)));
    begin_frame(&ctx, UNIX_EPOCH, true);
    assert_eq!(requested_repaint(&ctx), None);
    note_visible(&ctx);
    assert_eq!(requested_repaint(&ctx), Some(Duration::from_millis(100)));
}

#[test]
fn two_skeletons_at_the_same_clock_show_the_same_phase_at_the_same_screen_point() {
    // provenance: owner decision 1 (docs/plans/wave-18.md): phase-locked across the window; the
    // gradient is a function of one clock and the screen point, so two bars (different widgets,
    // different frames) at one clock and one point get one colour, and moving the clock moves it.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 500.0));
    let tokens = crest::Tokens::of(false);
    let at = |ms: u64| UNIX_EPOCH + Duration::from_millis(ms);
    let point = egui::pos2(480.0, 250.0);
    let first = crest::crest_at(point, screen, at(700), &tokens);
    let second = crest::crest_at(point, screen, at(700), &tokens);
    assert_eq!(first, second);
    assert_eq!(
        crest::phase(at(700)).to_bits(),
        crest::phase(at(700)).to_bits()
    );
    // One period later is the same place; another moment is not.
    assert_eq!(
        first,
        crest::crest_at(point, screen, at(700 + 1400), &tokens)
    );
    assert_ne!(first, crest::crest_at(point, screen, at(0), &tokens));
}
