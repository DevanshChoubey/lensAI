//! The UX recheck's Topology issues (UXR-P1, P2, O1, O2 in `docs/plans/ux-recheck.md`), over the
//! hand-built views of `lensai_api::topology_fixtures`.
//!
//! provenance: derived from the plan's rows and the mock's `SCREENS.topology` (`tsel=none`,
//! `tzoom`, `topo-zoom`, `names=long` in `design/mock/index.html`, read 2026-11-30).

use super::{State, canvas, preview};
use crate::test_support::ready;
use crate::theme::Theme;
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use lensai_api::topology_fixtures as fx;
use lensai_core::{
    NamespaceScope, NodeId, NodeKind, Readiness, Tone, TopologyNode, TopologyOutcome,
};

struct Shot {
    outcome: TopologyOutcome,
    state: State,
}

const WIDTH: f32 = 1135.0;

fn harness(outcome: TopologyOutcome, selected: Option<&str>) -> Harness<'static, Shot> {
    let mut state = State::default();
    if let Some(id) = selected {
        state.select(NodeId(id.to_owned()));
    }
    let mut h = Harness::builder()
        .with_size(vec2(WIDTH, 760.0))
        .build_ui_state(
            |ui, shot: &mut Shot| {
                if !ready(ui.ctx()) {
                    return;
                }
                preview(
                    ui,
                    &Theme::light(),
                    "staging-eu",
                    &NamespaceScope::All,
                    &mut shot.state,
                    &shot.outcome,
                );
            },
            Shot { outcome, state },
        );
    h.run_steps(4);
    h
}

fn shown(h: &Harness<'_, Shot>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn ok() -> TopologyOutcome {
    TopologyOutcome::View(fx::view_ok())
}

// derived: UXR-P1: with nothing selected there is no details panel, so the canvas takes the full
// width. The panel is 320 wide; at full width the last card (the external host, layer 5) ends past
// where the panel would start (1135 - 320 = 815).
#[test]
fn with_nothing_selected_there_is_no_panel_and_the_canvas_is_full_width() {
    let h = harness(ok(), None);
    assert!(!shown(&h, "Close details"));
    assert!(!shown(&h, "Why these edges exist"));
    let host = h.get_by_label_contains("External host ledger-db.example.com");
    assert!(host.rect().right() > WIDTH - 320.0, "{:?}", host.rect());
}

// derived: UXR-P1 and the mock's `topoSide`: a selection opens the panel with "Close details"
// (title "Close (Esc)"); Close empties the selection and the panel goes.
#[test]
fn the_panel_has_a_close_button_that_clears_the_selection() {
    let mut h = harness(ok(), Some("svc-pg"));
    assert!(shown(&h, "Why these edges exist"));
    h.get_by_label("Close details").click();
    h.run_steps(3);
    assert_eq!(h.state().state.selected(), None);
    assert!(!shown(&h, "Why these edges exist"));
}

// derived: UXR-P1: Esc closes the details too.
#[test]
fn esc_closes_the_details_panel() {
    let mut h = harness(ok(), Some("svc-pg"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().state.selected(), None);
    assert!(!shown(&h, "Close details"));
}

// derived: UXR-P2: the cap banner is one line ("Showing 150 of 412 objects · 262 hidden") with a
// Details disclosure; the per-kind counts are behind it until it is opened.
#[test]
fn the_cap_banner_is_one_line_with_the_counts_behind_details() {
    let mut h = harness(TopologyOutcome::View(fx::view_capped()), None);
    assert!(shown(&h, "Showing 150 of 412 objects \u{b7} 262 hidden"));
    assert!(!shown(&h, "262 are hidden: 61 Deployments"));
    h.get_by_label("Details").click();
    h.run_steps(3);
    assert!(shown(&h, "262 are hidden: 61 Deployments"));
}

// derived: UXR-O1 and the mock's `topo-zoom` (steps of 25, "Back to 100%"): Ctrl+= and Ctrl+-
// change the canvas zoom, Ctrl+0 fits; egui's own GUI zoom stays at 1.
#[test]
fn ctrl_plus_minus_and_zero_zoom_the_canvas_not_the_window() {
    let mut h = harness(ok(), None);
    assert_eq!(h.state().state.zoom(), 100);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Equals);
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 125);
    assert!((h.ctx.zoom_factor() - 1.0).abs() < f32::EPSILON);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Minus);
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 75);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 100);
    assert!((h.ctx.zoom_factor() - 1.0).abs() < f32::EPSILON);
}

// derived: UXR-O1: the controls zoom in and out, the level resets to 100%, and Fit fits.
#[test]
fn the_zoom_controls_change_the_level() {
    let mut h = harness(ok(), None);
    h.get_by_label("Zoom in").click();
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 125);
    h.get_by_label("Zoom level 125%, reset").click();
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 100);
    h.get_by_label("Zoom out").click();
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 75);
    h.get_by_label("Fit").click();
    h.run_steps(2);
    assert_eq!(h.state().state.zoom(), 100);
}

// derived: UXR-O2 and the mock's card (`mid(n.n, rd ? 14 : 21)`, a separate `rdp` pill): the
// ready count is its own text and never cut; the name keeps both ends around `…`.
#[test]
fn a_long_name_is_cut_in_the_middle_and_the_ready_count_is_its_own_pill() {
    let node = TopologyNode {
        id: NodeId("dep-canary".to_owned()),
        kind: NodeKind::Deployment,
        namespace: Some("checkout".to_owned()),
        name: "checkout-api-canary-7d9f8c6b5-2xkqp".to_owned(),
        port: None,
        readiness: Readiness::Counts { ready: 0, total: 3 },
        tone: Tone::Bad,
        lines: None,
    };
    let mut h = Harness::new_ui(move |ui| {
        // The test context has egui's default fonts only, so a default family stands in.
        let font = egui::FontId::proportional(12.0);
        let (name, ready) = canvas::name_and_ready(ui.painter(), &node, &font, 130.0);
        assert_eq!(ready.as_deref(), Some("0/3"));
        assert!(name.contains('\u{2026}'), "{name}");
        assert!(name.starts_with("check"), "{name}");
        assert!(name.ends_with("xkqp"), "{name}");
    });
    h.run();
}
