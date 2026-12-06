//! The generic lists through the whole app, over `FixtureBackend` (rule E4).
//!
//! provenance: derived from `design/mock/index.html` (`KINDS`: the rows and their counts) and
//! rules A1, C5, D10. The demo fixture repeats the mock's rows (`demo_kinds.rs`); no number here
//! comes from the engine's output. The sorting test scripts its own rows, with the order worked
//! out by hand.

use super::rig::{self, H, see, shown};
use crate::app::tests::wait_until;
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, Scenario, Step};
use kubecortex_core::{
    Cell, ContextId, ContextInfo, KindRow, NamespacePhase, NamespaceRow, ResourceKind, ResultScope,
};

/// (sidebar title, the freshness line, the first row's name in the mock's `KINDS`).
const LISTS: [(&str, &str, &str); 14] = [
    (
        "StatefulSets",
        "Live, watching 2 statefulsets",
        "fraud-score",
    ),
    ("DaemonSets", "Live, watching 2 daemonsets", "node-exporter"),
    ("Jobs", "Live, watching 4 jobs", "ledger-export-29421840"),
    ("CronJobs", "Live, watching 2 cronjobs", "cart-cleanup"),
    ("Services", "Live, watching 4 services", "checkout-api"),
    ("Ingresses", "Live, watching 3 ingresses", "shop"),
    (
        "Network policies",
        "Live, watching 3 network policies",
        "payments-default-deny",
    ),
    (
        "ConfigMaps",
        "Live, watching 3 configmaps",
        "gateway-config",
    ),
    (
        "Autoscalers",
        "Live, watching 2 autoscalers",
        "checkout-api",
    ),
    (
        "Volume claims",
        "Live, watching 3 volume claims",
        "data-fraud-score-0",
    ),
    ("Volumes", "Live, watching 2 volumes", "pvc-3f2a91c0"),
    (
        "Storage classes",
        "Live, watching 2 storage classes",
        "standard",
    ),
    (
        "Service accounts",
        "Live, watching 3 service accounts",
        "payments-gateway",
    ),
    (
        "Roles and bindings",
        "Live, watching 3 roles and bindings",
        "payments-readers",
    ),
];

fn staging() -> H {
    rig::open(FixtureBackend::demo(), egui::Key::Num2)
}

#[test]
fn every_list_opens_with_its_mock_rows() {
    for (title, line, first) in LISTS {
        let mut h = staging();
        rig::go(&mut h, title);
        see(&mut h, line);
        assert!(shown(&h, first), "{title} shows {first}");
    }
}

#[test]
fn a_forbidden_list_says_so_and_is_not_an_empty_table() {
    // derived: the fixture's prod-payments forbids Services (`demo.rs`), and rule A1.
    let mut h = rig::open(FixtureBackend::demo(), egui::Key::Num3);
    rig::go(&mut h, "Services");
    see(&mut h, "You cannot list services here");
    assert!(!shown(&h, "No services"));
    assert!(!shown(&h, "Live, watching 0"));
}

#[test]
fn a_partial_list_names_what_is_missing() {
    // derived: prod-payments' Network policies miss `namespace ledger-sync` (`demo.rs`).
    let mut h = rig::open(FixtureBackend::demo(), egui::Key::Num3);
    rig::go(&mut h, "Network policies");
    see(&mut h, "Partial list: 1 could not be read");
    h.get_by_label("namespace ledger-sync");
    // The rows it could read are shown: the mock has three policies, one in ledger-sync.
    see(&mut h, "payments-default-deny");
}

#[test]
fn roles_on_prod_says_the_cluster_role_bindings_are_forbidden() {
    // derived: prod-payments has role bindings but no cluster-wide ones (`demo.rs`).
    let mut h = rig::open(FixtureBackend::demo(), egui::Key::Num3);
    rig::go(&mut h, "Roles and bindings");
    see(&mut h, "Partial list");
    wait_until(&mut h, "the missing kind", |h| {
        shown(h, "ClusterRoleBinding")
    });
    // The notice says it is partial and that the kind could not be read.
    assert!(shown(&h, "Partial list"));
    assert!(shown(&h, "payments-readers"));
}

fn lab() -> FixtureBackend {
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/lab.yaml".into(),
        is_current: false,
    };
    let row = |name: &str, keys: u64| KindRow {
        kind: Some(ResourceKind::ConfigMap),
        name: name.to_owned(),
        namespace: Some("x".to_owned()),
        created: None,
        cells: vec![
            Cell::Text(name.to_owned()),
            Cell::Text("x".to_owned()),
            Cell::Number(keys),
            Cell::None,
        ],
    };
    let namespace = NamespaceRow {
        name: "x".to_owned(),
        phase: NamespacePhase::Active,
        created: None,
    };
    let scenario = Scenario {
        namespaces: vec![Step::Rows(vec![namespace], ResultScope::Complete)],
        kinds: [(
            ResourceKind::ConfigMap,
            vec![Step::Rows(
                vec![row("ten", 10), row("nine", 9), row("two", 2)],
                ResultScope::Complete,
            )],
        )]
        .into(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

/// The row of the name `name`, as its top edge.
fn top(h: &H, name: &str) -> f32 {
    h.get_by_label(name).rect().min.y
}

#[test]
fn sorting_a_number_column_puts_9_before_10() {
    // derived: 2 < 9 < 10 by value. Sorted as text they would be 10, 2, 9, which is what a
    // `Cell::Text` column does (`CellKey::Text` docs); the rows are named so the names' own
    // order (nine, ten, two) is a third order, and cannot pass by accident.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "ConfigMaps");
    see(&mut h, "Live, watching 3 configmaps");
    h.get_by_label("Keys").click();
    h.run_steps(3);
    assert!(top(&h, "two") < top(&h, "nine"), "2 before 9");
    assert!(top(&h, "nine") < top(&h, "ten"), "9 before 10");
    h.get_by_label("Keys").click();
    h.run_steps(3);
    assert!(top(&h, "ten") < top(&h, "nine"), "descending: 10 before 9");
    assert!(top(&h, "nine") < top(&h, "two"), "descending: 9 before 2");
}
