//! The Nodes screen driven through the whole app over `FixtureBackend` (rule E4: no network, no
//! wall clock). All rows are fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, F5): `NODES` (four nodes in
//! eu-a, eu-b, eu-c, eu-a; one cordoned on an older kubelet, one whose kubelet stopped posting),
//! `SCREENS.nodes` (columns, the Cordon or Uncordon button per row), `kindDetail` (the detail:
//! conditions, taints, Cordon and Drain) and `CONFIRMS` (drain: "`DaemonSet` and static pods
//! stay"); and rules A1 (a forbidden list is not an empty one; a figure that was not computed is
//! not a number), A4, A7 (order: the name, whichever way the column runs) and D10. The pod counts
//! are hand-counted from the fixture's eight staging-eu pods in `lensai-api`'s `demo.rs` (five on
//! ip-10-4-1-21, two on ip-10-4-2-57, none elsewhere, one pending and unscheduled), against 58
//! allocatable pods per node. Ages are hand-derived from kubectl's `HumanDuration`. The status
//! words ("Ready, cordoned") are the mock's; the other copy is this screen's own (`words.rs`).

use crate::app::App;
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use lensai_api::{FixtureBackend, Gate, Scenario, Step, fixture_epoch};
use lensai_core::{
    Action, ActionRisk, ContextId, ContextInfo, NamespacePhase, NamespaceRow, NodeReady, NodeRow,
    QueryErrorKind, ResultScope,
};
use std::time::Duration;

type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

const N1: &str = "ip-10-4-1-21.example.internal";
const N2: &str = "ip-10-4-2-57.example.internal";
const N3: &str = "ip-10-4-3-08.example.internal";
const N4: &str = "ip-10-4-1-90.example.internal";

/// By name, which is the screen's default order (rule A7).
const ORDER: [&str; 4] = [N1, N4, N2, N3];

fn open_nodes(backend: FixtureBackend, key: egui::Key) -> H {
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching") || has_label(h, "Signed out.")
    });
    h.get_all_by_label("Nodes")
        .next()
        .expect("a Nodes entry in the sidebar or tab bar")
        .click();
    h.run_steps(2);
    h
}

/// staging-eu of the demo: the four nodes of the mock.
fn demo_staging() -> H {
    let mut h = open_nodes(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        egui::Key::Num2,
    );
    wait_until(&mut h, "live nodes", |h| {
        has_label(h, "Live, watching 4 nodes")
    });
    // The pods watch answers on its own thread; the counts need it.
    wait_until(&mut h, "pod counts", |h| has_label(h, "5 / 58"));
    h
}

fn y_of(h: &H, label: &str) -> f32 {
    h.get_by_label(label).rect().min.y
}

fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

/// One context `lab` whose nodes follow `nodes`.
fn lab(nodes: Vec<Step<NodeRow>>) -> FixtureBackend {
    let namespaces = vec![Step::Rows(
        vec![NamespaceRow {
            name: "web".to_owned(),
            phase: NamespacePhase::Active,
            created: fixture_epoch().checked_sub(Duration::from_hours(48)),
        }],
        ResultScope::Complete,
    )];
    let scenario = Scenario {
        namespaces,
        nodes,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info("lab"), scenario)])
}

fn bare_node(name: &str) -> NodeRow {
    NodeRow {
        name: name.to_owned(),
        ready: NodeReady::Ready,
        roles: Vec::new(),
        unschedulable: false,
        kubelet_version: None,
        internal_ip: None,
        zone: None,
        allocatable_pods: None,
        allocatable_cpu_millis: None,
        allocatable_memory_bytes: None,
        taints: Vec::new(),
        pressures: Vec::new(),
        conditions: Vec::new(),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    }
}

fn select_and_open(h: &mut H, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

#[test]
fn the_list_shows_the_fixtures_nodes_in_name_order_with_the_mocks_columns() {
    let h = demo_staging();
    // "Pods" is also a sidebar entry, so it is only required to be there.
    for header in [
        "Name", "Status", "Zone", "Version", "CPU", "Memory", "Pods", "Age",
    ] {
        assert!(h.get_all_by_label(header).count() >= 1, "a {header} header");
    }
    let ys: Vec<f32> = ORDER.iter().map(|name| y_of(&h, name)).collect();
    assert!(
        ys.windows(2).all(|pair| pair[0] < pair[1]),
        "rows run top to bottom in {ORDER:?}, got y {ys:?}"
    );
    for age in ["41d", "88d", "2d"] {
        assert!(h.get_all_by_label(age).count() >= 1, "an age of {age}");
    }
    for version in ["v1.34.2", "v1.34.1"] {
        assert!(h.get_all_by_label(version).count() >= 1, "{version}");
    }
}

#[test]
fn status_pills_say_ready_cordoned_and_unknown_as_the_rows_report_them() {
    let h = demo_staging();
    // One plain ready node; one ready under memory pressure (the fixture's MemoryPressure
    // condition is True); one cordoned (Ready and spec.unschedulable); one whose kubelet stopped
    // posting: its Ready condition is Unknown (the fixture's NodeStatusUnknown).
    assert_eq!(h.get_all_by_label("Ready").count(), 1);
    assert_eq!(h.get_all_by_label("Ready, memory pressure").count(), 1);
    assert_eq!(h.get_all_by_label("Ready, cordoned").count(), 1);
    assert_eq!(h.get_all_by_label("Unknown").count(), 1);
}

#[test]
fn the_pods_column_is_the_engines_count_over_allocatable() {
    let h = demo_staging();
    h.get_by_label("5 / 58");
    h.get_by_label("2 / 58");
    // Two nodes run none of the eight listed pods.
    assert_eq!(h.get_all_by_label("0 / 58").count(), 2);
}

#[test]
fn under_a_one_namespace_scope_the_pods_column_says_n_a_and_never_a_number() {
    let mut h = demo_staging();
    h.get_by_label("Namespace scope: All namespaces").click();
    wait_until(&mut h, "the namespace list", |h| has_label(h, "monitoring"));
    h.run_steps(3);
    h.get_all_by_label("checkout")
        .last()
        .expect("the popup entry")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "four n/a", |h| {
        h.query_all_by_label("n/a").count() == 4
    });
    assert!(h.query_by_label("5 / 58").is_none());
    assert!(h.query_by_label("0 / 58").is_none());
}

#[test]
fn a_node_with_nothing_reported_says_so_instead_of_showing_zero_or_blank() {
    // derived: `allocatable_pods` and `kubelet_version` are `None` until the kubelet has reported
    // them (NodeRow docs); the screen must not print 0 or "".
    let h = open_nodes(
        lab(vec![Step::Rows(
            vec![bare_node("bare-1")],
            ResultScope::Complete,
        )]),
        egui::Key::Num1,
    );
    h.get_by_label("bare-1");
    assert!(h.get_all_by_label("not reported").count() >= 1);
    assert!(h.query_by_label("0 / 0").is_none());
}

#[test]
fn the_filter_keeps_rows_whose_name_zone_or_role_matches() {
    let mut h = demo_staging();
    h.get_by_role(Role::TextInput).focus();
    h.run_steps(1);
    h.get_by_role(Role::TextInput).type_text("eu-c");
    h.run_steps(3);
    h.get_by_label(N3);
    assert!(h.query_by_label(N1).is_none());
    h.get_by_role(Role::TextInput).type_text("zzz");
    h.run_steps(3);
    h.get_by_label_contains("zzz");
    assert!(h.query_by_label(N3).is_none());
}

#[test]
fn a_forbidden_list_is_the_forbidden_state_and_never_a_table() {
    let forbidden = Step::Failed(
        QueryErrorKind::Forbidden,
        "nodes is forbidden: the user cannot list resource \"nodes\" at the cluster scope"
            .to_owned(),
    );
    let h = open_nodes(lab(vec![forbidden]), egui::Key::Num1);
    h.get_by_label("You cannot list nodes here");
    assert!(h.query_by_label("Version").is_none());
}

#[test]
fn an_empty_live_list_says_so_and_a_hanging_one_says_connecting() {
    let h = open_nodes(
        lab(vec![Step::Rows(Vec::new(), ResultScope::Complete)]),
        egui::Key::Num1,
    );
    h.get_by_label_contains("No nodes in this cluster");
    let h = open_nodes(lab(vec![Step::Hang]), egui::Key::Num1);
    // Wave 18: the first read is a skeleton, named for what is read.
    h.get_by_label_contains("Loading nodes from");
}

#[test]
fn the_cordon_button_of_a_row_opens_the_confirmation_for_that_node() {
    let mut h = demo_staging();
    h.get_by_label(&format!("Cordon {N1}")).click();
    wait_until(&mut h, "the dialog", |h| has_label(h, "Cordon node?"));
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    // The effect sentence pins the action, the target (a node: no namespace) and the context.
    h.get_by_label_contains(&format!("Cordons node {N1} on staging-eu"));
    h.get_by_label("Cordon node");
    assert_eq!(Action::CordonNode.risk(), ActionRisk::Write);
}

#[test]
fn a_cordoned_node_offers_uncordon_instead_of_cordon() {
    let mut h = demo_staging();
    assert!(h.query_by_label(&format!("Cordon {N3}")).is_none());
    assert!(h.query_by_label(&format!("Uncordon {N1}")).is_none());
    h.get_by_label(&format!("Uncordon {N3}")).click();
    wait_until(&mut h, "the dialog", |h| has_label(h, "Uncordon node?"));
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.get_by_label_contains(&format!("Uncordons node {N3} on staging-eu"));
}

#[test]
fn enter_opens_the_detail_with_conditions_taints_and_the_three_actions() {
    let mut h = demo_staging();
    select_and_open(&mut h, N3);
    h.get_by_label("Node, cluster-scoped, on");
    h.get_by_label("Close node");
    h.get_by_label("Conditions");
    h.get_by_label("Taints");
    // The fixture's own taint for a cordoned node: since Wave 25 its key and its effect (the
    // approved mock's `node25`).
    wait_until(&mut h, "the whole node", |h| has_label(h, "Not set:"));
    h.get_by_label("node.kubernetes.io/unschedulable");
    h.get_by_label("NoSchedule");
    h.get_by_label("Uncordon");
    // provenance: derived from the owner's feedback ("a right pane should open in single click and
    // double click should expand that pane") and the mock's Esc rule (design/mock/NOTES.md, Object
    // side pane): Esc steps back one mode, expanded to pane to closed, so closing takes two presses.
    h.get_by_label("Drain");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Close node");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close node").is_none());
}

#[test]
fn the_detail_of_the_unreachable_node_shows_its_unknown_condition_and_taint() {
    let mut h = demo_staging();
    select_and_open(&mut h, N4);
    // Since Wave 25 the whole node is read: its conditions table has the reason and the message.
    wait_until(&mut h, "the whole node", |h| has_label(h, "Not set:"));
    h.get_all_by_label_contains("NodeStatusUnknown")
        .next()
        .expect("the reason of the unknown condition");
    h.get_by_label("node.kubernetes.io/unreachable");
    h.get_by_label("NoExecute");
}

#[test]
fn the_detail_buttons_open_cordon_and_drain_confirmations_for_that_node() {
    let mut h = demo_staging();
    select_and_open(&mut h, N1);
    h.get_by_label("Cordon").click();
    wait_until(&mut h, "the dialog", |h| has_label(h, "Cordon node?"));
    // The plan grows the dialog and moves its buttons. Clicking Cancel while the dry run was still
    // on its way could land where the button had been, on a slow runner; wait for the plan, as the
    // Drain half below does, so the click is on the laid-out button.
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.run_steps(5);
    h.get_by_label_contains("Cancel").click();
    wait_until(&mut h, "the dialog to close", |h| {
        !has_label(h, "Cordon node?")
    });
    h.get_by_label("Drain").click();
    wait_until(&mut h, "the dialog", |h| has_label(h, "Drain node?"));
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.get_by_label_contains(&format!("Drains node {N1} on staging-eu"));
    // Drain is the destructive one: the dialog is styled by this risk.
    assert_eq!(Action::DrainNode.risk(), ActionRisk::Destructive);
}

#[test]
fn a_blocked_drain_shows_the_partial_outcome_through_the_real_app_path() {
    // The demo's staging-eu has a PodDisruptionBudget on the payments gateway: draining
    // ip-10-4-2-57 leaves that pod (lensai-api `demo.rs`, `drain_blocked`).
    let mut h = demo_staging();
    select_and_open(&mut h, N2);
    h.get_by_label("Drain").click();
    wait_until(&mut h, "the plan", |h| has_label(h, "Dry run: allowed."));
    h.run_steps(5);
    h.get_by_label("Drain node").click();
    wait_until(&mut h, "the outcome", |h| has_label(h, "Drain partly done"));
    h.get_by_label_contains("payments/payments-gateway-66b4d7c8f-lm5sd");
    h.get_by_label_contains("The node stays cordoned");
    // Nothing is left to cancel once an outcome is shown.
    assert!(
        h.query_by_label_contains("Switching context or namespace")
            .is_none()
    );
}

#[test]
fn a_detail_whose_node_left_the_list_says_so_instead_of_showing_old_facts() {
    // The list loses the first node once the detail is open: a gate, not a pause, so a slow
    // machine cannot drop the row before the test has opened it.
    let gate = Gate::new();
    let steps = vec![
        Step::Rows(
            vec![bare_node("web-1"), bare_node("web-2")],
            ResultScope::Complete,
        ),
        Step::Until(gate.clone()),
        Step::Rows(vec![bare_node("web-2")], ResultScope::Complete),
        Step::Hang,
    ];
    let mut h = open_nodes(lab(steps), egui::Key::Num1);
    select_and_open(&mut h, "web-1");
    h.get_by_label("Close node");
    gate.open();
    wait_until(&mut h, "the node to leave", |h| {
        has_label(h, "web-1 is no longer listed")
    });
    // derived: the pane's own header (with its close button) stays to say so; what must go is the
    // old facts and the actions on them.
    h.get_by_label("Close node");
    assert!(h.query_by_label("Drain").is_none());
    assert!(h.query_by_label("Conditions").is_none());
}

#[test]
fn the_keymap_drives_the_list_without_a_click_and_stays_quiet_in_the_filter() {
    // derived: wave-3 close-out item 3: Nodes keys come from the keymap scope, not from egui
    // focus, so no row needs a click first; and a focused text field keeps Down and Enter.
    let mut h = demo_staging();
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Close node");
    // derived: the mock's Esc rule: expanded to pane to closed (see the Enter test above).
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Close node").is_none());
    h.key_press(egui::Key::Slash);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("i");
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("Close node").is_none());
}

#[test]
fn the_cpu_and_memory_columns_show_the_engines_figures_with_their_percent() {
    // derived: the fixture gives each node 4000 m and 16 GiB allocatable; the metrics are 2650 m
    // on one node, 2650 * 100 / 4000 = 66.25, rounded down to 66%; and 14.6 GiB of 16 GiB is
    // 91.25%, rounded down to 91% (the engine's rule: percent rounded down).
    let mut h = demo_staging();
    wait_until(&mut h, "a CPU figure", |h| has_label(h, "2650m (66%)"));
    wait_until(&mut h, "a memory figure", |h| {
        has_label(h, "14.6 GiB (91%)")
    });
}

#[test]
fn without_a_metrics_server_the_cpu_and_memory_cells_say_unknown_never_zero() {
    let mut h = open_nodes(
        lab(vec![Step::Rows(
            vec![bare_node("solo")],
            ResultScope::Complete,
        )]),
        egui::Key::Num1,
    );
    wait_until(&mut h, "live nodes", |h| {
        has_label(h, "Live, watching 1 node")
    });
    // `query_all`, not `get_all`: the latter panics while no cell says "unknown" yet, which would
    // end the wait on the first frame instead of waiting for the usage read to answer.
    wait_until(&mut h, "unknown usage", |h| {
        h.query_all_by_label("unknown").count() >= 2
    });
    assert!(h.query_all_by_label_contains("(0%)").next().is_none());
}

/// Rows with the mock's CPU figures over 4000 m and 16 GiB allocatable each; `None` use means
/// metrics-server has no sample for the node.
fn usage_rows(figures: &[(&str, Option<(u64, u64)>)]) -> (Vec<NodeRow>, super::words::Usage) {
    use lensai_core::{Freshness, NodeUsage, QueryResult, Snapshot};
    let rows: Vec<NodeRow> = figures
        .iter()
        .map(|(name, _)| NodeRow {
            allocatable_cpu_millis: Some(4000),
            allocatable_memory_bytes: Some(16 << 30),
            ..bare_node(name)
        })
        .collect();
    let at = fixture_epoch();
    let samples = figures
        .iter()
        .filter_map(|(name, use_)| {
            use_.map(|(cpu_millis, memory_bytes)| NodeUsage {
                node: (*name).to_owned(),
                cpu_millis,
                memory_bytes,
                at,
            })
        })
        .collect();
    let metrics = QueryResult::Value(Snapshot {
        value: samples,
        freshness: Freshness::Snapshot { at },
        scope: ResultScope::Complete,
    });
    let usage = super::words::Usage::Cells(lensai_api::Api::node_usage(&rows, &metrics));
    (rows, usage)
}

fn order_by(
    rows: &[NodeRow],
    usage: &super::words::Usage,
    column: usize,
    descending: bool,
) -> Vec<String> {
    let counts = super::words::PodCounts::Unavailable("not counted".to_owned());
    let sort = crate::screens::table::Sort { column, descending };
    super::list::visible(rows, "", sort, (&counts, usage))
        .iter()
        .map(|r| r.name.clone())
        .collect()
}

#[test]
fn the_cpu_column_sorts_by_the_percent_so_410m_comes_before_2650m() {
    // derived: the mock's NODES use 410 m, 2650 m and 3720 m of 4000 m allocatable, which the
    // engine rounds down to 10%, 66% and 93%. Numerically 410 < 2650 < 3720; as label text
    // ("2650m (66%)" < "3720m (93%)" < "410m (10%)") the order would be 2650, 3720, 410. A node
    // with no sample has no percent and goes last whichever way the column runs.
    let (rows, usage) = usage_rows(&[
        ("a-2650", Some((2650, 0))),
        ("b-nosample", None),
        ("c-410", Some((410, 0))),
        ("d-3720", Some((3720, 0))),
    ]);
    let cpu = super::list::CPU;
    assert!(super::list::sortable(cpu));
    assert_eq!(
        order_by(&rows, &usage, cpu, false),
        ["c-410", "a-2650", "d-3720", "b-nosample"]
    );
    assert_eq!(
        order_by(&rows, &usage, cpu, true),
        ["d-3720", "a-2650", "c-410", "b-nosample"]
    );
}

#[test]
fn the_memory_column_sorts_by_the_percent() {
    // derived: 14.6, 11.2 and 3.1 GiB of 16 GiB allocatable are 91.25%, 70% and 19.4%, shown
    // as 91, 70 and 19; "14.6 GiB (91%)" sorts before "3.1 GiB (19%)" as text, but not as a
    // figure. Bytes: 14.6 GiB = 14950 MiB (14950.4, rounded), 11.2 GiB = 11469 MiB, 3.1 GiB = 3174 MiB.
    let mib = 1 << 20;
    let (rows, usage) = usage_rows(&[
        ("a-14", Some((0, 14_950 * mib))),
        ("b-3", Some((0, 3_174 * mib))),
        ("c-11", Some((0, 11_469 * mib))),
    ]);
    let memory = super::list::MEMORY;
    assert_eq!(
        order_by(&rows, &usage, memory, false),
        ["b-3", "c-11", "a-14"]
    );
}
