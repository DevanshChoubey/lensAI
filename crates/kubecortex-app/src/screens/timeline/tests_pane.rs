//! The Timeline with an object's pane open beside the feed, at 1440 by 900 over the demo
//! backend's `staging-eu`, with one saved change of Deployment `payments/payments-gateway`.
//!
//! provenance: derived from `design/mock/index.html`:
//! - `.dhead{padding:16px 16px 12px}` and `.dsec{padding:14px 16px}`: the pane's content starts
//!   16 px in from its divider.
//! - `.split{grid-template-columns:minmax(0,1fr) ...}` with `.vb-main{min-width:0}`: the list
//!   column is what is left of the pane, and its text wraps inside it
//!   (`.split > .pane + .pane .t td{overflow-wrap:anywhere}`), so nothing runs under the pane.
//! - `SCREENS.timeline` draws `w40Seg("w40tw", ...)` and `w40Seg("w40tr", ...)` in the header
//!   whether or not `S.gsel` is set: the filters stay beside a pane.
//! - `paneHead(ICONS[list], kind, ns, name, st, ...)`: a 36 px icon tile (`.dhead .kic`), the
//!   line "Deployment in payments on staging-eu", and a ready chip from `DEPLOYS` ("1/3 ready").
//!   The demo backend's payments-gateway has 3 desired, 1 ready (`demo_workloads.rs`).

use super::tests::{AppH, FixedClock, MIN, Tmp, change, has_label, header};
use crate::app::tests::{harness_over, wait_until};
use crate::app::{App, Services};
use crate::screens::side_pane;
use egui::Rect;
use egui_kittest::kittest::Queryable;
use kubecortex_api::history_store::file_name;
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::{ContextId, ResourceKind, Settings};
use std::sync::Arc;

fn pane_open() -> (AppH, Tmp) {
    let tmp = Tmp::new();
    let row = change(
        "payments",
        ResourceKind::Deployment,
        "payments-gateway",
        MIN * 5,
        "Generation 6 to 7: replicas 2 to 3",
    );
    let text = format!("{}\n{}\n", header(), serde_json::to_string(&row).unwrap());
    let staging = ContextId("staging-eu".to_owned());
    std::fs::write(tmp.path().join(file_name(&staging)), text).unwrap();
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        history_dir: Some(tmp.path().to_path_buf()),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(crate::shell::ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Timeline");
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the saved change", |h| {
        has_label(h, "replicas 2 to 3")
    });
    h.get_all_by_label("payments-gateway")
        .next()
        .unwrap()
        .click();
    wait_until(&mut h, "the pane", |h| has_label(h, "In this timeline"));
    h.run_steps(5);
    (h, tmp)
}

fn pane(h: &AppH) -> Rect {
    side_pane::drawn_at(&h.ctx).expect("a pane was drawn")
}

/// The rectangles of the nodes labelled `text`, in the pane or beside it.
fn rects(h: &AppH, text: &str) -> Vec<Rect> {
    h.query_all_by_label(text).map(|n| n.rect()).collect()
}

#[test]
fn the_panes_content_starts_16_points_in_from_its_divider() {
    let (h, _tmp) = pane_open();
    let left = pane(&h).left();
    for text in ["In this timeline", "Open in Deployments"] {
        let at = rects(&h, text)
            .into_iter()
            .find(|r| r.left() >= left - 1.0)
            .unwrap_or_else(|| panic!("{text} in the pane"));
        assert!(
            at.left() - left >= 15.5,
            "{text} starts {} in from the divider",
            at.left() - left
        );
    }
}

#[test]
fn nothing_in_the_list_runs_under_the_pane() {
    let (h, _tmp) = pane_open();
    let p = pane(&h);
    let cut: Vec<String> = [
        egui::accesskit::Role::Label,
        egui::accesskit::Role::Button,
        egui::accesskit::Role::ComboBox,
        egui::accesskit::Role::Link,
    ]
    .into_iter()
    .flat_map(|role| h.query_all_by_role(role))
    .filter(|n| {
        let r = n.rect();
        r.left() < p.left() - 1.0
            && r.left() > 240.0
            && r.top() > p.top()
            && r.bottom() < p.bottom()
            && r.right() > p.left() + 0.5
    })
    .map(|n| format!("{n:?}").chars().take(120).collect())
    .collect();
    assert!(cut.is_empty(), "cut by the pane: {cut:#?}");
}

#[test]
fn the_show_and_range_filters_stay_beside_the_pane() {
    let (h, _tmp) = pane_open();
    let left = pane(&h).left();
    for text in ["All", "Warnings only", "15 min", "1 hour", "6 hours"] {
        let shown = rects(&h, text)
            .into_iter()
            .any(|r| r.right() <= left + 0.5 && r.left() > 240.0);
        assert!(shown, "{text} is not drawn left of the pane");
    }
}

#[test]
fn the_pane_head_names_kind_namespace_context_and_readiness() {
    let (h, _tmp) = pane_open();
    let left = pane(&h).left();
    let in_pane = |text: &str| {
        h.query_all_by_label_contains(text)
            .any(|n| n.rect().left() >= left - 1.0)
    };
    assert!(in_pane("Deployment in payments on"));
    assert!(in_pane("staging-eu"));
    assert!(in_pane("1/3 ready"));
}
