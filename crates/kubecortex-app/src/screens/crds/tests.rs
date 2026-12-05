//! The Custom resources screen over `FixtureBackend` and the app's watch probe (rule E4).
//!
//! provenance: derived from `design/mock/index.html`. `CRD_GROUPS` names the six groups and the
//! twelve kinds in them (`Constraint` forbidden); the `crds` branch of `kindDetail` names the
//! Certificate instances (shop-tls and api-tls in `ingress`, True, 60d; dash-tls in
//! `monitoring`, False, 2h) and their columns (Name, Namespace, Ready, Age). The mock's counts
//! per kind and its "27 kinds" are sample figures the engine does not have, so they are not
//! asserted: the header here counts what discovery returned (the twelve kinds listed in KINDS).
//! The sorting and partial tests script their own rows, with the order worked out by hand.

use super::groups;
use crate::app::probe::probed;
use crate::app::tests::wait_until;
use crate::screens::kinds::rig::{self, H, WIDE, see, shown};
use crate::theme::Theme;
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{FixtureBackend, Scenario, Step};
use kubecortex_core::{
    Access, ApiGroupKinds, Cell, ContextId, ContextInfo, CrdKind, CustomList, KindRow,
    NamespacePhase, NamespaceRow, QueryError, QueryErrorKind, QueryResult, ResultScope, Target,
    Tone,
};

/// The six groups of the mock's `CRD_GROUPS`, in the engine's (sorted) order.
const GROUPS: [&str; 6] = [
    "argoproj.io",
    "cert-manager.io",
    "external-secrets.io",
    "gateway.networking.k8s.io",
    "monitoring.example.com",
    "policy.example.com",
];

/// The twelve kinds of `CRD_GROUPS`.
const KINDS: [&str; 12] = [
    "Application",
    "AppProject",
    "Certificate",
    "ClusterIssuer",
    "Issuer",
    "ExternalSecret",
    "SecretStore",
    "Gateway",
    "HTTPRoute",
    "PrometheusRule",
    "ServiceMonitor",
    "Constraint (forbidden)",
];

fn kind_button<'h>(h: &'h H, name: &'h str) -> egui_kittest::Node<'h> {
    h.get_by_role_and_label(Role::Button, name)
}

fn staging() -> H {
    let mut h = rig::open(FixtureBackend::demo(), egui::Key::Num2);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "12 kinds in 6 API groups");
    h
}

#[test]
fn staging_lists_six_groups_and_twelve_kinds_with_constraint_forbidden() {
    let h = staging();
    for group in GROUPS {
        assert!(shown(&h, group), "group {group}");
    }
    for kind in KINDS {
        kind_button(&h, kind);
    }
    // The badge is there as text too, and the listable ones say where their instances live.
    assert!(shown(&h, "forbidden"));
    assert!(shown(&h, "namespaced"));
    assert!(shown(&h, "cluster"));
    // No number per kind: discovery has none (the mock's 14, 31 and so on are samples).
    assert!(!shown(&h, "14"));
}

/// The kind filter: the screen's own text field. Wave 20 adds the header's namespace field on a
/// screen that has no shell list filter, so the role alone names two.
fn kind_filter(h: &H) -> egui_kittest::Node<'_> {
    h.get_all_by_role(Role::TextInput)
        .find(|n| n.accesskit_node().label().as_deref() != Some("Filter the namespace list"))
        .expect("the kind filter")
}

#[test]
fn the_filter_narrows_the_kinds_by_kind_or_group_name() {
    let mut h = staging();
    kind_filter(&h).click();
    h.run_steps(2);
    kind_filter(&h).type_text("issuer");
    h.run_steps(3);
    // Issuer and ClusterIssuer match by kind; their group is shown with them, no other.
    kind_button(&h, "Issuer");
    kind_button(&h, "ClusterIssuer");
    assert!(shown(&h, "cert-manager.io"));
    assert!(!shown(&h, "argoproj.io"));
    assert!(
        h.query_by_role_and_label(Role::Button, "Certificate")
            .is_none()
    );
}

#[test]
fn opening_certificate_shows_its_columns_and_rows_and_watches_it() {
    let (mut h, _clock, live) = probed(WIDE);
    crate::app::probe::open_staging(&mut h);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "12 kinds in 6 API groups");
    assert!(!live.custom(), "nothing is watched before a kind is opened");
    kind_button(&h, "Certificate").click();
    wait_until(&mut h, "the custom watch", |_| live.custom());
    see(&mut h, "Live, watching 3 certificates");
    // The server's columns, then the mock's three rows. The mock prints dash-tls's age as `2h`;
    // the screen prints what the age column prints everywhere. derived: kubectl's
    // `HumanDuration` (`kubecortex-core/src/age.rs`, tests `minutes_only_under_three_hours`): two
    // hours is 120 minutes, which is under 180 and so prints `120m`; 60 days print `60d`.
    for text in [
        "Name",
        "Namespace",
        "Ready",
        "Age",
        "shop-tls",
        "api-tls",
        "dash-tls",
    ] {
        assert!(shown(&h, text), "{text}");
    }
    assert!(shown(&h, "True") && shown(&h, "False"));
    assert!(shown(&h, "60d") && shown(&h, "120m"));
    // The facts come from discovery.
    assert!(shown(&h, "cert-manager.io") && shown(&h, "v1") && shown(&h, "Namespaced"));
    // Closing goes back to the kinds and drops the watch.
    h.get_by_label("Close details").click();
    wait_until(&mut h, "the watch to stop", |_| !live.custom());
    assert!(!shown(&h, "shop-tls"));
    kind_button(&h, "Certificate");
}

#[test]
fn leaving_the_screen_drops_the_watch_and_coming_back_resumes_it() {
    let (mut h, _clock, live) = probed(WIDE);
    crate::app::probe::open_staging(&mut h);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "12 kinds in 6 API groups");
    kind_button(&h, "Certificate").click();
    wait_until(&mut h, "the custom watch", |_| live.custom());
    rig::go(&mut h, "Pods");
    wait_until(&mut h, "the watch to stop", |_| !live.custom());
    rig::go(&mut h, "Custom resources");
    wait_until(&mut h, "the watch to resume", |_| live.custom());
    see(&mut h, "Live, watching 3 certificates");
}

#[test]
fn switching_context_drops_the_open_kind() {
    let (mut h, _clock, live) = probed(WIDE);
    crate::app::probe::open_staging(&mut h);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "12 kinds in 6 API groups");
    kind_button(&h, "Certificate").click();
    wait_until(&mut h, "the custom watch", |_| live.custom());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the watch to stop", |_| !live.custom());
    h.run_steps(5);
    assert!(!live.custom(), "the new context has the kind closed");
    assert!(!shown(&h, "shop-tls"));
}

#[test]
fn a_forbidden_kind_says_forbidden_and_opens_no_watch() {
    let (mut h, _clock, live) = probed(WIDE);
    crate::app::probe::open_staging(&mut h);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "12 kinds in 6 API groups");
    kind_button(&h, "Certificate").click();
    wait_until(&mut h, "the custom watch", |_| live.custom());
    // Opening the forbidden kind from an open one stops that watch and opens none.
    // Beside the half-window pane the groups are one column: this one is below the fold.
    kind_button(&h, "Constraint (forbidden)").scroll_to_me();
    h.run_steps(4);
    kind_button(&h, "Constraint (forbidden)").click();
    wait_until(&mut h, "the watch to stop", |_| !live.custom());
    see(&mut h, "You cannot list Constraint instances here");
    assert!(shown(&h, "RBAC refusal, not an empty list"));
    assert!(shown(&h, "constraints.policy.example.com"));
    h.run_steps(5);
    assert!(!live.custom());
}

#[test]
fn a_context_with_no_discovery_says_so_in_words() {
    // derived: prod-payments has no discovery script (`demo.rs`), so `discover` is Unsupported
    // with the fixture's reason: not an empty grid (rule A1).
    let mut h = rig::open(FixtureBackend::demo(), egui::Key::Num3);
    rig::go(&mut h, "Custom resources");
    see(
        &mut h,
        "Listing custom resource kinds is not supported here",
    );
    assert!(shown(&h, "the fixture has no discovery for this context"));
    assert!(
        h.query_by_role_and_label(Role::Button, "Certificate")
            .is_none()
    );
}

/// A list that fell back to the plain columns.
fn plain_list() -> CustomList {
    CustomList {
        columns: ["Name", "Namespace", "Age"].map(str::to_owned).to_vec(),
        rows: vec![KindRow {
            kind: None,
            name: "plain-one".to_owned(),
            namespace: Some("x".to_owned()),
            created: None,
            cells: vec![
                Cell::Text("plain-one".to_owned()),
                Cell::Text("x".to_owned()),
                Cell::None,
            ],
        }],
    }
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
    let row = |name: &str, replicas: u64| KindRow {
        kind: None,
        name: name.to_owned(),
        namespace: Some("x".to_owned()),
        created: None,
        cells: vec![
            Cell::Text(name.to_owned()),
            Cell::Text("x".to_owned()),
            Cell::Number(replicas),
            Cell::Status {
                tone: Tone::Ok,
                label: "Synced".to_owned(),
            },
        ],
    };
    let namespace = NamespaceRow {
        name: "x".to_owned(),
        phase: NamespacePhase::Active,
        created: None,
    };
    let kind = |kind: &str, plural: &str| CrdKind {
        group: "example.com".to_owned(),
        version: "v1".to_owned(),
        kind: kind.to_owned(),
        plural: plural.to_owned(),
        namespaced: true,
        access: Access::Listable,
    };
    let list = CustomList {
        columns: ["Name", "Namespace", "Replicas", "State"]
            .map(str::to_owned)
            .to_vec(),
        rows: vec![row("ten", 10), row("nine", 9), row("two", 2)],
    };
    let plain = plain_list();
    let why = "printer columns: the server did not return a Table (HTTP 406)".to_owned();
    let scenario = Scenario {
        namespaces: vec![Step::Rows(vec![namespace], ResultScope::Complete)],
        discovery: Some(vec![ApiGroupKinds {
            group: "example.com".to_owned(),
            kinds: vec![kind("Plain", "plains"), kind("Widget", "widgets")],
        }]),
        custom: [
            (
                ("example.com".to_owned(), "widgets".to_owned()),
                vec![Step::Rows(vec![list], ResultScope::Complete)],
            ),
            (
                ("example.com".to_owned(), "plains".to_owned()),
                vec![Step::Rows(
                    vec![plain],
                    ResultScope::Partial { missing: vec![why] },
                )],
            ),
        ]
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
fn a_column_sorts_by_its_cell_key_so_9_comes_before_10() {
    // derived: 2 < 9 < 10 by value. Sorted as text they would be 10, 2, 9; the rows are named so
    // their own order (nine, ten, two) is a third order, and cannot pass by accident.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    kind_button(&h, "Widget").click();
    see(&mut h, "Live, watching 3 widgets");
    // The default sort is the name: nine, ten, two.
    assert!(top(&h, "nine") < top(&h, "ten") && top(&h, "ten") < top(&h, "two"));
    h.get_by_label("Replicas").click();
    h.run_steps(3);
    assert!(top(&h, "two") < top(&h, "nine"), "2 before 9");
    assert!(top(&h, "nine") < top(&h, "ten"), "9 before 10");
    h.get_by_label("Replicas").click();
    h.run_steps(3);
    assert!(top(&h, "ten") < top(&h, "nine"), "descending: 10 before 9");
    // A status cell is a pill with the converter's label, not a number or a guess.
    assert!(shown(&h, "Synced"));
}

#[test]
fn a_list_that_fell_back_to_the_plain_columns_is_partial_and_says_why() {
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    kind_button(&h, "Plain").click();
    see(&mut h, "Partial list: 1 could not be read");
    assert!(shown(&h, "the server did not return a Table (HTTP 406)"));
    assert!(shown(&h, "The columns shown are the ones the server sent"));
    for text in ["Name", "Namespace", "Age", "plain-one"] {
        assert!(shown(&h, text), "{text}");
    }
    assert!(!shown(&h, "Ready"));
}

// ---- What discovery answered, when it is not a list (A1) ----

struct Body {
    result: Option<QueryResult<Vec<ApiGroupKinds>>>,
    filter: String,
}

fn render(result: Option<QueryResult<Vec<ApiGroupKinds>>>) -> Harness<'static, Body> {
    Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .build_ui_state(
            |ui, body: &mut Body| {
                if crate::test_support::ready(ui.ctx()) {
                    groups::body(
                        ui,
                        &Theme::light(),
                        (body.result.as_ref(), "staging-eu"),
                        (&mut body.filter, &mut None),
                        None,
                        &mut super::Nav::default(),
                    );
                }
            },
            Body {
                result,
                filter: String::new(),
            },
        )
}

fn error(kind: QueryErrorKind, message: &str) -> QueryError {
    QueryError {
        kind,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: None,
            kind: "CustomResourceDefinition".to_owned(),
            name: None,
        },
        message: message.to_owned(),
    }
}

fn one_kind() -> Vec<ApiGroupKinds> {
    let kind = CrdKind {
        group: "example.com".to_owned(),
        version: "v1".to_owned(),
        kind: "Widget".to_owned(),
        plural: "widgets".to_owned(),
        namespaced: true,
        access: Access::Listable,
    };
    vec![ApiGroupKinds {
        group: "example.com".to_owned(),
        kinds: vec![kind],
    }]
}

fn said(result: Option<QueryResult<Vec<ApiGroupKinds>>>, text: &str) {
    let mut h = render(result);
    h.run_steps(3);
    assert!(
        h.query_by_label_contains(text).is_some(),
        "expected {text:?} on screen"
    );
}

#[test]
fn discovery_not_answered_yet_says_so_and_is_not_an_empty_grid() {
    said(None, "Discovering custom resources on staging-eu");
}

#[test]
fn discovery_refused_failed_or_unsupported_are_three_different_things() {
    said(
        Some(QueryResult::Error(error(
            QueryErrorKind::Forbidden,
            "customresourcedefinitions is forbidden",
        ))),
        "You cannot list custom resource definitions here",
    );
    said(
        Some(QueryResult::Error(error(
            QueryErrorKind::ConnectionFailed,
            "connection refused",
        ))),
        "Cannot reach staging-eu",
    );
    said(
        Some(QueryResult::Unsupported {
            reason: "no discovery here".to_owned(),
        }),
        "Listing custom resource kinds is not supported here",
    );
}

#[test]
fn an_empty_discovery_is_a_result_and_a_partial_one_names_what_is_missing() {
    let snapshot = |value, scope| {
        QueryResult::Value(kubecortex_core::Snapshot {
            value,
            freshness: kubecortex_core::Freshness::Snapshot {
                at: kubecortex_api::fixture_epoch(),
            },
            scope,
        })
    };
    said(
        Some(snapshot(Vec::new(), ResultScope::Complete)),
        "No custom resource kinds in this cluster",
    );
    let partial = ResultScope::Partial {
        missing: vec!["widgets.example.com: the access check failed (HTTP 500)".to_owned()],
    };
    said(
        Some(snapshot(one_kind(), partial.clone())),
        "Partial list: 1 could not be checked and is not listed",
    );
    said(
        Some(snapshot(one_kind(), partial)),
        "widgets.example.com: the access check failed (HTTP 500)",
    );
}

#[test]
fn the_filter_matches_ignoring_case_and_keeps_a_whole_group_whose_name_matches() {
    let all = vec![
        ApiGroupKinds {
            group: "cert-manager.io".to_owned(),
            kinds: ["Certificate", "Issuer"]
                .map(|k| crd("cert-manager.io", k))
                .to_vec(),
        },
        ApiGroupKinds {
            group: "argoproj.io".to_owned(),
            kinds: ["Application"].map(|k| crd("argoproj.io", k)).to_vec(),
        },
    ];
    let names = |filter: &str| -> Vec<String> {
        groups::visible(&all, filter)
            .iter()
            .flat_map(|g| g.kinds.iter().map(|k| k.kind.clone()))
            .collect()
    };
    assert_eq!(names(""), ["Certificate", "Issuer", "Application"]);
    assert_eq!(
        names("  CERT "),
        ["Certificate", "Issuer"],
        "group name matches"
    );
    assert_eq!(names("issu"), ["Issuer"], "kind name matches");
    assert_eq!(names("appl"), ["Application"]);
    assert_eq!(names("nothing"), Vec::<String>::new());
}

fn crd(group: &str, kind: &str) -> CrdKind {
    CrdKind {
        group: group.to_owned(),
        version: "v1".to_owned(),
        kind: kind.to_owned(),
        plural: format!("{}s", kind.to_lowercase()),
        namespaced: true,
        access: Access::Listable,
    }
}

// ---- Keys: the keymap's `Scope::Kinds` ----

#[test]
fn rows_start_at_the_first_and_stop_at_the_ends() {
    // derived: the generic lists' rule (`kinds/mod.rs::keys`): with nothing under the cursor a
    // move in either direction lands on the first row; the ends hold.
    use super::step_index;
    assert_eq!(step_index(None, 1, 3), Some(0));
    assert_eq!(step_index(None, -1, 3), Some(0));
    assert_eq!(step_index(Some(0), 1, 3), Some(1));
    assert_eq!(step_index(Some(2), 1, 3), Some(2));
    assert_eq!(step_index(Some(0), -1, 3), Some(0));
    assert_eq!(step_index(Some(1), -5, 3), Some(0));
    assert_eq!(step_index(Some(1), 2, 0), None);
}

#[test]
fn down_and_enter_open_the_kind_under_the_cursor_and_escape_closes_the_panel() {
    // derived: the lab's one group lists Plain then Widget (the engine's order). Down lands on
    // the first, Down again on Widget; Enter opens it (the same as a click) and Esc closes it,
    // one thing per press, dropping the watch.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    assert!(!shown(&h, "Live, watching 3 widgets"), "Down only moves");
    h.key_press(egui::Key::Enter);
    see(&mut h, "Live, watching 3 widgets");
    h.key_press(egui::Key::Escape);
    see(&mut h, "2 kinds in 1 API group");
    assert!(!shown(&h, "Live, watching 3 widgets"));
}

#[test]
fn the_slash_key_puts_the_cursor_in_the_kind_filter() {
    // derived: the keymap's `Filter` (`/`) on every list screen; the filter is the screen's one
    // text field.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    assert!(!kind_filter(&h).is_focused());
    h.key_press(egui::Key::Slash);
    h.run_steps(3);
    assert!(kind_filter(&h).is_focused());
}

#[test]
fn the_custom_resources_screen_has_the_list_hint_bar() {
    // derived: wave-3 close-out: a list screen's bottom bar offers Rows, Open, Close and ends with
    // Search; the Home bar (no keys) must not be what this screen shows.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    for word in ["Rows", "Open", "Close", "Search"] {
        assert!(shown(&h, word), "the bar offers {word}");
    }
}

#[test]
fn enter_expands_the_kinds_pane_and_esc_steps_back_then_closes_it() {
    // derived: the owner's feedback ("a right pane should open in single click and double click
    // should expand that pane") and the mock's Esc rule (design/mock/NOTES.md, Object side
    // pane): a pane opened by a click expands with Enter, Esc goes back beside the list, and a
    // second Esc closes it, dropping the watch.
    let mut h = rig::open(lab(), egui::Key::Num1);
    rig::go(&mut h, "Custom resources");
    see(&mut h, "2 kinds in 1 API group");
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    see(&mut h, "Live, watching 3 widgets");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Collapse");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Close details");
    assert!(shown(&h, "Live, watching 3 widgets"));
    h.key_press(egui::Key::Escape);
    see(&mut h, "2 kinds in 1 API group");
    assert!(!shown(&h, "Live, watching 3 widgets"));
}
