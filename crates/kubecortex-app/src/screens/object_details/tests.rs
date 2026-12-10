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
use kubecortex_api::{FixtureBackend, Scenario, SettingsStore, Step};
use kubecortex_core::{
    ContextId, ContextInfo, NodeReady, NodeRow, ObjectRef, PodPhase, PodRow, QueryError,
    QueryErrorKind, QueryResult, ReadyCount, ResourceKind, ResultScope, Settings, Target,
    WindowButtons,
};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Tall enough for a whole pane.
pub(super) const TALL: egui::Vec2 = egui::vec2(1440.0, 2400.0);

/// A list, one of its rows, and sections the mock has for the kind.
pub(super) const PANES: [(&str, &str, &[&str]); 18] = [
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

pub(super) fn staging(buttons: WindowButtons, size: egui::Vec2) -> H {
    let mut h = over(FixtureBackend::demo(), buttons, size);
    open_context(&mut h, egui::Key::Num2);
    h
}

pub(super) fn over(backend: FixtureBackend, buttons: WindowButtons, size: egui::Vec2) -> H {
    over_clocked(backend, buttons, size, Arc::new(TestClock::default()))
}

pub(super) fn over_clocked(
    backend: FixtureBackend,
    buttons: WindowButtons,
    size: egui::Vec2,
    clock: Arc<TestClock>,
) -> H {
    let settings = Settings {
        window_buttons: buttons,
        ..Settings::default()
    };
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    };
    let app = App::with_services(Arc::new(backend), clock, Arc::new(|| {}), services)
        .with_zone(ClockZone::Utc);
    harness_over(app, size)
}

/// A section's heading in the pane.
pub(super) fn heading<'a>(h: &'a H, title: &'a str) -> Option<Node<'a>> {
    h.query_all_by_role_and_label(Role::Button, title).next()
}

/// Opens the pane of `row` in the list `title`.
pub(super) fn open(h: &mut H, title: &str, row: &str) {
    go(h, title);
    see(h, row);
    // Rows land as their reads answer; click the row once it stays put.
    crate::test_support::wait_still(h, row, |h| {
        h.query_all_by_label(row).next().map(|n| n.rect())
    });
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
    h.get_by_label("checkout-api-db");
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
                super::show_pod(ui, &Theme::light(), clock, (&of.context, &read));
            }
        });
        h.run_steps(4);
        h.get_by_label("Labels, settings and the rest could not be read");
        h.get_by_label(words);
    }
}

// derived: rule D7. The demo's Secrets carry a copy of themselves in an annotation, as `kubectl
// apply` leaves it; its text (`meta()` in the fixture) must not reach the screen.
#[test]
fn a_secrets_copy_of_itself_is_not_shown() {
    let mut h = staging(WindowButtons::Right, TALL);
    open(&mut h, "Secrets", "payments-gateway-db");
    heading(&h, "Annotations").expect("the section").click();
    h.run_steps(3);
    see(&mut h, "kubectl.kubernetes.io/last-applied-configuration");
    assert!(!shown(&h, "\"kind\":\"Example\""));
}

// derived: rule A1 and the approved mock's partial node (`02-node-partial.png`): the section is
// "partial", names what is left out and says "at least" with no percent. Two pods are read, and
// each of the demo's containers asks for 250m of CPU and 256 MiB: 500m of 4 cores, 512 MiB.
#[test]
fn a_node_whose_pods_are_read_in_part_says_so_and_gives_a_lower_bound() {
    let pod = |name: &str| PodRow {
        namespace: "web".to_owned(),
        name: name.to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: Some("node-a".to_owned()),
        created: None,
    };
    let node = NodeRow {
        name: "node-a".to_owned(),
        ready: NodeReady::Ready,
        roles: Vec::new(),
        unschedulable: false,
        kubelet_version: None,
        internal_ip: None,
        zone: None,
        allocatable_pods: Some(110),
        allocatable_cpu_millis: Some(4000),
        allocatable_memory_bytes: Some(16 << 30),
        taints: Vec::new(),
        pressures: Vec::new(),
        conditions: Vec::new(),
        created: None,
    };
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let part = ResultScope::Partial {
        missing: vec!["namespace payments (forbidden)".to_owned()],
    };
    let scenario = Scenario {
        namespaces: vec![Step::Rows(Vec::new(), ResultScope::Complete), Step::Hang],
        pods: vec![
            Step::Rows(vec![pod("api-1"), pod("api-2")], part),
            Step::Hang,
        ],
        nodes: vec![Step::Rows(vec![node], ResultScope::Complete), Step::Hang],
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(info, scenario)]);
    let mut h = over(backend, WindowButtons::Right, TALL);
    open_context(&mut h, egui::Key::Num1);
    open(&mut h, "Nodes", "node-a");
    see(&mut h, "Not counted: namespace payments (forbidden).");
    see(&mut h, "at least 0.5 of 4 cores");
    see(&mut h, "at least 512.0 MiB of 16.0 GiB");
    assert!(!shown(&h, "cores, 12%"));
    see(&mut h, "Not read: namespace payments (forbidden).");
}

// Wave 37, History. provenance: derived from design/mock/NOTES.md "Feature gaps" (History tab:
// Started row, chips, a Diff per change, the By column) and from the scripted reads in
// `fixture_backend/problems.rs` (the second read changes payments-gateway's image 6.4.2 -> 7.0.0
// and its observedGeneration 14 -> 15, and adds a Warning event).
#[test]
fn the_history_tab_shows_what_was_seen_to_change_after_the_recording_started() {
    let clock = Arc::new(TestClock::default());
    let mut h = over_clocked(
        FixtureBackend::demo(),
        WindowButtons::Right,
        TALL,
        Arc::clone(&clock),
    );
    open_context(&mut h, egui::Key::Num2);
    open(&mut h, "Deployments", "payments-gateway");
    h.get_all_by_label("History tab")
        .last()
        .expect("tab")
        .click();
    // Nothing seen to change yet: the mock's empty state, "Nothing changed" (`ghist=empty`).
    see(&mut h, "Nothing changed");
    assert!(!shown(&h, "ProgressDeadlineExceeded"));
    // Fifteen seconds on, the recorder reads again and sees the second scripted list.
    clock.advance(20);
    see(&mut h, "ProgressDeadlineExceeded");
    see(
        &mut h,
        "Recording started: KubeCortex AI opened this context.",
    );
    see(&mut h, "Warning event");
    see(&mut h, "Status");
    see(&mut h, "Spec");
    see(&mut h, "not recorded");
    assert!(shown(&h, "helm"));
}

// provenance: derived from the mock's `ghist=denied` state: "Events: no access in this namespace,
// so only spec and status changes are shown." The fixture's read says events were refused.
#[test]
fn a_recorder_that_could_not_list_events_says_so_and_still_shows_the_changes() {
    let clock = Arc::new(TestClock::default());
    let mut h = over_clocked(
        FixtureBackend::demo_with_history_events_denied(),
        WindowButtons::Right,
        TALL,
        Arc::clone(&clock),
    );
    open_context(&mut h, egui::Key::Num2);
    open(&mut h, "Deployments", "payments-gateway");
    h.get_all_by_label("History tab")
        .last()
        .expect("tab")
        .click();
    clock.advance(20);
    see(
        &mut h,
        "Events: no access in this namespace, so only spec and status changes are shown.",
    );
    see(
        &mut h,
        "Recording started: KubeCortex AI opened this context.",
    );
}
