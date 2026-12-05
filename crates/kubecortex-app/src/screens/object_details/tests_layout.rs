//! How the panes and the lists beside them are laid out (the review of Wave 25): every pane has the
//! same margins, no list loses the names of its rows, and what is cut shows in full on hover.
//!
//! Provenance: derived from the coordinator's review of 2026-12-05 and the built-in kinds' panes.

use super::tests::{PANES, TALL, heading, open, staging};
use super::tests_more::{OPERATORS, open_operator, open_release};
use crate::screens::kinds::rig::{H, go, see};
use egui::accesskit::Role;
use egui::{Rect, vec2};
use egui_kittest::kittest::Queryable;
use kubecortex_core::WindowButtons;

const BUTTONS: [WindowButtons; 2] = [WindowButtons::Left, WindowButtons::Right];

/// The left edge of the open pane: the headings of its sections span it.
fn pane_left(h: &H) -> f32 {
    heading(h, "Object").expect("the section").rect().left()
}

/// Where `label` is drawn in the pane, the first one when there are more.
fn in_pane(h: &H, label: &str) -> Rect {
    let left = pane_left(h);
    let mut all = h.query_all_by_label(label).map(|n| n.rect());
    all.find(|r| r.left() >= left)
        .unwrap_or_else(|| panic!("{label} in the pane"))
}

#[test]
fn every_heading_in_an_operators_pane_has_the_margin_of_its_facts() {
    for buttons in BUTTONS {
        for width in [1280.0, 1440.0] {
            for (title, row, words) in [
                (
                    "KEDA scalers",
                    "orders-worker",
                    &["Target", "Triggers", "Conditions"][..],
                ),
                (
                    "Flux resources",
                    "legacy-chart",
                    &["Revision", "Conditions"],
                ),
                ("Secret sync", "db-creds", &["Trace"]),
                ("Karpenter", "general", &["Taints", "NodeClaims"]),
                (
                    "Vertical recommendations",
                    "fraud-score",
                    &["Target", "Recommendation per container"],
                ),
                (
                    "Scaling",
                    "payments-gateway",
                    &["How it scales", "Replica history"],
                ),
            ] {
                let mut h = staging(buttons, vec2(width, 2400.0));
                open_operator(&mut h, title, row);
                let left = pane_left(&h);
                for word in words {
                    see(&mut h, word);
                    let mut all = h.query_all_by_role_and_label(Role::Label, word);
                    let at = all.find(|n| n.rect().left() >= left - 1.0);
                    let margin =
                        at.unwrap_or_else(|| panic!("{title} {word}")).rect().left() - left;
                    assert!((margin - 16.0).abs() < 1.0, "{title} {word}: {margin}");
                }
            }
        }
    }
}

#[test]
fn an_operators_pane_has_the_spacing_of_a_built_in_kinds() {
    for buttons in BUTTONS {
        let name_under_buttons = |h: &H, name: &str| {
            let expand = h.get_by_label("Expand").rect();
            in_pane(h, name).top() - expand.bottom()
        };
        let mut h = staging(buttons, TALL);
        open(&mut h, "Volumes", "pvc-3f2a91c0");
        let built_in = name_under_buttons(&h, "pvc-3f2a91c0");
        for (title, row) in OPERATORS {
            let mut h = staging(buttons, TALL);
            open_operator(&mut h, title, row);
            let here = name_under_buttons(&h, row);
            assert!((here - built_in).abs() < 1.5, "{title}: {here} {built_in}");
        }
        // With no buttons under the status, the facts follow it as they follow a Secret's buttons.
        open(&mut h, "Secrets", "payments-gateway-db");
        let after = in_pane(&h, "Type").top() - in_pane(&h, "Delete\u{2026}").bottom();
        for (title, row, status, next) in [
            (
                "Vertical recommendations",
                "fraud-score",
                "Update mode Off",
                "Target",
            ),
            (
                "Karpenter",
                "general",
                "At its memory limit",
                "No more NodeClaims in this pool",
            ),
        ] {
            let mut h = staging(buttons, TALL);
            open_operator(&mut h, title, row);
            h.run_steps(4);
            let here = in_pane(&h, next).top() - in_pane(&h, status).bottom();
            assert!(
                here <= after + 12.0,
                "{title}: {here} {after} {} {}",
                in_pane(&h, next),
                in_pane(&h, status)
            );
        }
    }
}

/// The room the pane leaves at the window's width, and the least it can leave.
const PANE_WIDTHS: [Option<f32>; 2] = [None, Some(4000.0)];

#[test]
fn no_list_beside_a_pane_loses_the_names_of_its_rows() {
    let named = |h: &H, title: &str, name: &str| {
        let left = pane_left(h);
        let mut all = h.query_all_by_label(name).map(|n| n.rect());
        assert!(
            all.any(|r| r.left() < left && r.width() >= 30.0),
            "{title}: {name}"
        );
    };
    for wide in PANE_WIDTHS {
        for width in [1280.0, 1440.0] {
            let size = vec2(width, 1400.0);
            let start = || {
                let h = staging(WindowButtons::Right, size);
                if let Some(wide) = wide {
                    let id = egui::Id::new("lens-side-pane-width");
                    h.ctx.data_mut(|d| d.insert_temp(id, wide));
                }
                h
            };
            for (title, row, _) in PANES {
                let mut h = start();
                open(&mut h, title, row);
                h.run_steps(2);
                if heading(&h, "Object").is_some() {
                    named(&h, title, row);
                }
            }
            for (title, row) in OPERATORS {
                let mut h = start();
                open_operator(&mut h, title, row);
                h.run_steps(2);
                named(&h, title, row);
                let left = pane_left(&h);
                assert_eq!(wide.is_some(), (width - left) / width > 0.55, "{title}");
                let others: &[&str] = match title {
                    "Secret sync" => &["SecretStore aws-sm", "ExternalSecret api-keys", "aws-sm"],
                    "Scaling" => &["NodePool general"],
                    "Karpenter" => &["orders-worker-6d5-a", "burst-q9w4z"],
                    "KEDA scalers" => &["rabbitmq-credentials"],
                    _ => &[],
                };
                for name in others {
                    named(&h, title, name);
                }
                if title == "Argo CD applications" {
                    let sync = h.get_by_label_contains("Sync applications").rect();
                    assert!(sync.right() <= left, "{sync} {left}");
                }
            }
            let mut h = start();
            open_release(&mut h);
            named(&h, "Helm releases", "payments-gateway");
        }
    }
}

#[test]
fn a_cut_text_shows_in_full_on_hover_and_once() {
    for (title, row, texts) in [
        ("Nodes", "ip-10-4-1-21", &["Ready, memory pressure"][..]),
        (
            "Flux resources",
            "legacy-chart",
            &["No Ready condition yet"],
        ),
        (
            "Secret sync",
            "db-creds",
            &["Failing: InvalidProviderConfig"],
        ),
        (
            "KEDA scalers",
            "orders-worker",
            &[
                "mode, queueName, value",
                "rabbitmq-credentials",
                "ScaledObjectPaused",
            ],
        ),
    ] {
        for text in texts {
            // Changed in Wave 28 (was 1280); derived: Wave 28 mock, owner approved 2026-12-06: the
            // 72 px rail is
            // gone, so 1208 keeps the content as wide as before.
            let mut h = staging(WindowButtons::Right, vec2(1208.0, 1400.0));
            if title == "Nodes" {
                go(&mut h, title);
                see(&mut h, "Ready, memory pressure");
                h.get_by_label("ip-10-4-1-21.example.internal").click();
            } else {
                open_operator(&mut h, title, row);
            }
            h.run_steps(4);
            let spots: Vec<Rect> = h.query_all_by_label(text).map(|n| n.rect()).collect();
            // The narrowest is the cut one.
            let cut = spots.iter().min_by(|a, b| a.width().total_cmp(&b.width()));
            h.hover_at(cut.unwrap_or_else(|| panic!("{title}: {text}")).center());
            h.run_steps(12);
            let shown = h.query_all_by_label(text).count();
            assert_eq!(shown, spots.len() + 1, "{title}: {text} {spots:?}");
        }
    }
}

#[test]
fn no_sentence_ends_in_two_full_stops() {
    let mut h = staging(WindowButtons::Right, TALL);
    open_operator(&mut h, "Scaling", "payments-gateway");
    see(&mut h, "Replica history");
    h.get_by_label_contains("unknown were not observed. Only what this app saw");
}

#[test]
fn the_count_of_hidden_columns_is_clear_of_the_note_under_the_secrets() {
    for buttons in BUTTONS {
        for width in [1280.0, 1440.0] {
            let mut h = staging(buttons, vec2(width, 900.0));
            open(&mut h, "Secrets", "payments-gateway-db");
            let hidden = h.get_by_label_contains("columns hidden").rect();
            let note = h.get_by_label_contains("Values stay hidden").rect();
            assert!(hidden.bottom() + 8.0 <= note.top(), "{hidden} {note}");
        }
    }
}
