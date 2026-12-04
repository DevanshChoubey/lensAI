//! What a pane shows of its object, through the whole app over the demo fixtures, with the window
//! buttons at either end.
//!
//! provenance: derived from the approved mock (`s25` in `design/mock/index.html`, NOTES "Wave 25")
//! and the owner's question it answers: a pane shows the labels, and the rest, for every kind. The
//! names are the mock's rows, which the demo fixture repeats.

use super::Read;
use crate::app::tests::{TestClock, harness_over, wait_until};
use crate::app::{App, Services};
use crate::screens::kinds::rig::{H, go, open_context, see, shown};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui::accesskit::Role;
use egui_kittest::{Harness, Node, kittest::Queryable};
use lensai_api::{FixtureBackend, SettingsStore};
use lensai_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind, Settings, Target,
    WindowButtons,
};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Tall enough for a whole pane.
const TALL: egui::Vec2 = egui::vec2(1440.0, 2400.0);

/// A list, one of its rows, and sections the mock has for the kind.
const PANES: [(&str, &str, &[&str]); 18] = [
    (
        "Pods",
        "checkout-api-7d9f8c6b5-2xkqp",
        &["Environment", "Volumes", "Scheduling"],
    ),
    ("Deployments", "checkout-api", &["Pods", "Pod template"]),
    (
        "Nodes",
        "ip-10-4-1-21.example.internal",
        &["Requests", "Pods", "Capacity"],
    ),
    ("Secrets", "payments-gateway-db", &[]),
    ("StatefulSets", "fraud-score", &["Pods", "Pod template"]),
    ("DaemonSets", "node-exporter", &["Pods", "Pod template"]),
    ("Jobs", "ledger-export-29421840", &["Pods", "Pod template"]),
    ("CronJobs", "cart-cleanup", &["Pod template"]),
    ("Services", "checkout-api", &["Ports", "Endpoints"]),
    ("Ingresses", "shop", &[]),
    ("Network policies", "payments-default-deny", &[]),
    ("ConfigMaps", "gateway-config", &["Keys"]),
    ("Autoscalers", "checkout-api", &[]),
    ("Volume claims", "data-fraud-score-0", &["Used by"]),
    ("Volumes", "pvc-3f2a91c0", &[]),
    ("Storage classes", "standard", &[]),
    ("Service accounts", "payments-gateway", &[]),
    ("Roles and bindings", "payments-readers", &[]),
];

fn staging(buttons: WindowButtons, size: egui::Vec2) -> H {
    let settings = Settings {
        window_buttons: buttons,
        ..Settings::default()
    };
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, size);
    open_context(&mut h, egui::Key::Num2);
    h
}

/// A section's heading in the pane.
fn heading<'a>(h: &'a H, title: &'a str) -> Option<Node<'a>> {
    h.query_all_by_role_and_label(Role::Button, title).next()
}

/// Opens the pane of `row` in the list `title`.
fn open(h: &mut H, title: &str, row: &str) {
    go(h, title);
    see(h, row);
    h.get_all_by_label(row).next().expect("the row").click();
    wait_until(h, &format!("the pane of {title} {row}"), |h| {
        shown(h, "Not set:") || shown(h, "Read 0s ago") || shown(h, "could not be read")
    });
}

#[test]
fn every_kinds_pane_shows_its_labels_and_the_rest_with_the_window_buttons_at_either_end() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, TALL);
        for (title, row, sections) in PANES {
            open(&mut h, title, row);
            for section in sections.iter().chain(&["Labels", "Object"]) {
                assert!(
                    heading(&h, section).is_some(),
                    "{buttons:?}: {title} {row} has no {section}"
                );
            }
            // One of the demo's pods has none, and its pane says so.
            assert!(
                heading(&h, "Annotations").is_some() || shown(&h, "Not set: annotations"),
                "{buttons:?}: {title} {row} has no annotations"
            );
            assert!(!shown(&h, "not read yet"), "{title} {row}");
            assert!(!shown(&h, "could not be read"), "{title} {row}");
        }
    }
}

// derived: rule D7 and the owner's decision of 2026-12-05: a plain value is shown as written, a
// Secret's never is. The demo's containers have one of each.
#[test]
fn a_containers_environment_shows_plain_values_and_only_names_the_secret() {
    let mut h = staging(WindowButtons::Right, TALL);
    open(&mut h, "Deployments", "checkout-api");
    heading(&h, "Environment").expect("the section").click();
    see(&mut h, "LOG_LEVEL");
    h.get_by_label("info");
    h.get_by_label("DB_PASSWORD");
    see(&mut h, "from Secret");
    h.get_by_label("payments-db");
}

// derived: the owner's decision of 2026-12-05, "sections the user opens or closes stay that way on
// the next object until the app quits".
#[test]
fn a_section_stays_open_or_closed_on_the_next_object() {
    let mut h = staging(WindowButtons::Right, TALL);
    open(&mut h, "ConfigMaps", "gateway-config");
    assert!(!shown(&h, "example.com/owner"));
    heading(&h, "Annotations").expect("the section").click();
    heading(&h, "Labels").expect("the section").click();
    h.run_steps(3);
    assert!(shown(&h, "example.com/owner"));
    open(&mut h, "Services", "checkout-api");
    assert!(shown(&h, "example.com/owner"));
    assert!(!shown(&h, "app.kubernetes.io/managed-by"));
}

#[test]
fn a_pod_in_a_pane_opens_with_a_click() {
    let mut h = staging(WindowButtons::Left, TALL);
    open(&mut h, "Nodes", "ip-10-4-1-21.example.internal");
    h.get_by_label("cart-worker-5c8b7f9d4-hh2lz").click();
    wait_until(&mut h, "the pod", |h| {
        h.state().open_detail() == Some(("checkout", "cart-worker-5c8b7f9d4-hh2lz"))
    });
}

// derived: rule A1. A read that failed says why, and nothing is drawn as if it were empty.
#[test]
fn a_read_that_failed_says_why() {
    let of = ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: None,
        kind: ResourceKind::Node,
        name: "node-a".to_owned(),
    };
    let error = QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: of.context.clone(),
            namespace: None,
            kind: "Node".to_owned(),
            name: Some("node-a".to_owned()),
        },
        message: "nodes is forbidden".to_owned(),
    };
    for (answer, words) in [
        (QueryResult::Error(error), "nodes is forbidden"),
        (
            QueryResult::Unsupported {
                reason: "not handled here".to_owned(),
            },
            "not handled here",
        ),
    ] {
        let read = Read::Done(Arc::new(answer));
        let of = of.clone();
        let mut h = Harness::builder().build_ui(move |ui| {
            if crate::test_support::ready(ui.ctx()) {
                let clock = (UNIX_EPOCH, ClockZone::Utc);
                super::show(ui, &Theme::light(), clock, 16, (&of, &read));
            }
        });
        h.run_steps(4);
        h.get_by_label("Labels, settings and the rest could not be read");
        h.get_by_label(words);
    }
}
