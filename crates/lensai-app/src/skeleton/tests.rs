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
