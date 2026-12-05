//! Wave 23: several namespaces in scope at once, in the app.
//!
//! provenance: derived from NOTES "Wave 23" Z1 to Z8 and the mock's Wave 23 block: the namespaces
//! `checkout` (5 pods), `payments` (5) and `ledger-sync` (2), the pill's words and the note's.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_h7_assistant::{frames, running, shown};
use super::tests_w22_bar::{WIDTHS, assert_no_overlap, context};
use super::tests_w22_menus::{choose, menu};
use super::*;
use egui::accesskit::{Role, Toggled};
use egui::{Key, vec2};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};
use kubecortex_api::{
    FixtureBackend, Gate, NamespaceFault, Scenario, SettingsStore, Step, fixture_epoch,
};
use kubecortex_core::{
    NamespacePhase, PodPhase, ReadyCount, ResourceKind, ResultScope, Settings, WindowButtons,
};
use std::time::Duration;

type H = Harness<'static, App>;

const NAMESPACES: [(&str, usize); 4] = [
    ("checkout", 5),
    ("payments", 5),
    ("ledger-sync", 2),
    ("monitoring", 3),
];

fn scenario(fault: Option<(&str, NamespaceFault)>) -> Scenario {
    let created = fixture_epoch().checked_sub(Duration::from_hours(1));
    let pod = |namespace: &str, n: usize| PodRow {
        namespace: namespace.to_owned(),
        name: format!("{namespace}-{n}"),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: None,
        created,
    };
    let pods = NAMESPACES
        .iter()
        .flat_map(|(ns, n)| (0..*n).map(|n| pod(ns, n)))
        .collect();
    let namespaces = NAMESPACES
        .iter()
        .map(|(name, _)| NamespaceRow {
            name: (*name).to_owned(),
            phase: NamespacePhase::Active,
            created,
        })
        .collect();
    let mut out = Scenario {
        pods: vec![Step::Rows(pods, ResultScope::Complete)],
        namespaces: vec![Step::Rows(namespaces, ResultScope::Complete)],
        ..Scenario::default()
    };
    if let Some((ns, fault)) = fault {
        out.namespace_faults.insert(ns.to_owned(), fault);
    }
    out
}

fn scope(names: &[&str]) -> NamespaceScope {
    let names = names.iter().map(|n| (*n).to_owned()).collect();
    NamespaceScope::of(names).expect("a valid scope")
}

fn three() -> NamespaceScope {
    scope(&["checkout", "payments", "ledger-sync"])
}

fn set_scope(h: &mut H, scope: NamespaceScope) {
    let ui = egui::Ui::new(h.ctx.clone(), egui::Id::new("test"), egui::UiBuilder::new());
    running(h).apply(&ui, ShellEvent::ScopeChanged(scope));
    drop(ui);
    frames(h, 4);
}

fn open(size: egui::Vec2, buttons: WindowButtons, scenario: Scenario) -> H {
    let settings = Settings {
        window_buttons: buttons,
        ..Settings::default()
    };
    let backend = FixtureBackend::new(vec![
        (context("prod-payments"), self::scenario(None)),
        (context("staging-eu"), scenario),
    ]);
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    };
    let clock = Arc::new(TestClock::default());
    let app = App::with_services(Arc::new(backend), clock, Arc::new(|| {}), services)
        .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, size);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    for key in [Key::Num1, Key::Num2] {
        h.key_press_modifiers(egui::Modifiers::ALT, key);
        wait_until(&mut h, "the namespaces", |h| {
            h.query_all_by_label_contains("Cluster ").next().is_some()
        });
        frames(&mut h, 4);
    }
    running(&mut h).shell.go(NavItem::Pods);
    wait_until(&mut h, "the pods", |h| {
        has_label(h, "Live, watching 15 pods")
    });
    h
}

/// Pods in the three namespaces of the mock, in the state `fault` puts `payments` in.
fn pods(fault: Option<NamespaceFault>) -> H {
    let scenario = scenario(fault.map(|f| ("payments", f)));
    let mut h = open(vec2(1440.0, 900.0), WindowButtons::Left, scenario);
    set_scope(&mut h, three());
    h
}

// Z1, Z2: the counts are summed, the first namespace is named and the rest are "+2".
#[test]
fn several_namespaces_are_one_live_list_with_their_sum() {
    let mut h = pods(None);
    wait_until(&mut h, "the sum", |h| {
        has_label(h, "Live, watching 12 pods")
    });
    h.get_by_label("Namespace scope: checkout");
    h.get_by_label("And payments, ledger-sync");
    assert!(has_label(&h, "Status: 3 namespaces"));
    assert!(shown(&h, "payments-0") && shown(&h, "ledger-sync-1"));
    assert!(!shown(&h, "monitoring-0"));
}

// Z3: the rows of the others, a lower bound, a note that names it, and its Remove button. The list
// says "no access" and no count.
#[test]
fn a_refused_namespace_is_named_and_can_be_removed() {
    let mut h = pods(Some(NamespaceFault::Refused));
    wait_until(&mut h, "partial", |h| {
        has_label(h, "Partial \u{b7} 7+ pods")
    });
    h.get_by_label(
        "Your account cannot list pods in payments. The 7 pods below are from checkout and \
         ledger-sync; there may be more.",
    );
    h.get_by_label("And payments (no access), ledger-sync");
    h.get_by_label("Remove payments").click();
    frames(&mut h, 6);
    assert_eq!(running(&mut h).scope, scope(&["checkout", "ledger-sync"]));
    wait_until(&mut h, "the rest", |h| {
        has_label(h, "Live, watching 7 pods")
    });
    assert!(has_label(&h, "Status: checkout and ledger-sync"));
}

// Z4: its rows stay and say how old they are; the others are live.
#[test]
fn a_stale_namespaces_rows_say_how_old_they_are() {
    let mut h = pods(Some(NamespaceFault::Dropped));
    wait_until(&mut h, "stale", |h| {
        has_label(h, "Part stale \u{b7} 12 pods")
    });
    assert!(shown(&h, "stopped updating at"));
    let marked = h.query_all_by_label_contains("as of ").count();
    assert_eq!(marked, 5, "payments has 5 pods");
    h.get_by_label("Reconnect");
}

// Z5: a namespace that has not answered is named, and the count is "so far".
#[test]
fn a_connecting_namespace_is_named_until_it_answers() {
    let gate = Gate::default();
    let mut h = pods(Some(NamespaceFault::Silent(gate.clone())));
    wait_until(&mut h, "connecting", |h| {
        has_label(h, "Connecting \u{b7} 7+ pods so far")
    });
    h.get_by_label(
        "payments has not answered yet. The 7 pods below are from checkout and ledger-sync.",
    );
    gate.open();
    wait_until(&mut h, "all of them", |h| {
        has_label(h, "Live, watching 12 pods")
    });
}

// Z6: a refusal that names them all, never an empty list.
#[test]
fn every_namespace_refused_is_a_refusal_that_names_them() {
    let mut refused = scenario(None);
    for (ns, _) in NAMESPACES {
        let fault = NamespaceFault::Refused;
        refused.namespace_faults.insert(ns.to_owned(), fault);
    }
    let mut h = open(vec2(1440.0, 900.0), WindowButtons::Left, refused);
    set_scope(&mut h, three());
    wait_until(&mut h, "the refusal", |h| {
        has_label(
            h,
            "You cannot list pods in checkout, payments and ledger-sync",
        )
    });
    assert!(shown(&h, "No access"));
    assert!(shown(
        &h,
        "The cluster refused all 3. This does not mean they are empty."
    ));
    h.get_by_label("Choose namespaces").click();
    frames(&mut h, 4);
    wait_until(&mut h, "the list", |h| has_label(h, "3 of 4 in scope"));
}

// The bar holds the longest words at every width, with the window buttons at either end.
#[test]
fn nothing_in_the_bar_overlaps_with_several_namespaces() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        for width in WIDTHS {
            let gate = Gate::default();
            let fault = ("payments", NamespaceFault::Silent(gate));
            let size = vec2(width, 800.0);
            let mut h = open(size, buttons, scenario(Some(fault)));
            let long = "payments-reconciliation-batch-workers-eu-west";
            let mut names = vec![long, "payments", "checkout"];
            names.extend(["a", "b", "c", "d", "e", "f", "g"]);
            set_scope(&mut h, scope(&names));
            wait_until(&mut h, "connecting", |h| {
                has_label(h, "Connecting \u{b7} 5+ pods so far")
            });
            let what = format!("{width} px, buttons {buttons:?}");
            assert_no_overlap(&h, &what);
            h.get_by_label("Namespaces (N)").click();
            h.run_steps(3);
            assert_no_overlap(&h, &format!("{what}, the list open"));
        }
    }
}

// Z8: the menu of a namespace adds it to the ones in scope, or takes it out of several.
#[test]
fn a_namespaces_menu_adds_it_to_the_scope_or_removes_it() {
    let mut h = pods(None);
    wait_until(&mut h, "the sum", |h| {
        has_label(h, "Live, watching 12 pods")
    });
    menu(&mut h, "payments");
    assert!(!shown(&h, "Add payments to the scope"));
    choose(&mut h, "Remove payments from the scope");
    assert_eq!(running(&mut h).scope, scope(&["checkout", "ledger-sync"]));
    running(&mut h).shell.go(NavItem::Namespaces);
    frames(&mut h, 6);
    menu(&mut h, "payments");
    choose(&mut h, "Add payments to the scope");
    assert_eq!(
        running(&mut h).scope,
        scope(&["checkout", "ledger-sync", "payments"])
    );
}

// Rules A5 and D4: a context keeps its own namespaces while another is open.
#[test]
fn a_context_keeps_its_namespaces_and_gives_them_to_no_other() {
    let mut h = pods(None);
    running(&mut h).open_context(ContextId("prod-payments".to_owned()));
    frames(&mut h, 6);
    assert_eq!(running(&mut h).scope, NamespaceScope::All);
    assert!(!has_label(&h, "Status: 3 namespaces"));
    running(&mut h).open_context(ContextId("staging-eu".to_owned()));
    frames(&mut h, 6);
    assert_eq!(running(&mut h).scope, three());
}

// Rule D4: one watch runs for each namespace, and none is left when the scope or the screen
// changes.
#[test]
fn changing_the_scope_leaves_no_old_watch_running() {
    let (mut h, _clock, live) = super::probe::probed(vec2(1440.0, 900.0));
    super::probe::open_staging(&mut h);
    running(&mut h).shell.go(NavItem::Jobs);
    frames(&mut h, 6);
    let runs = |h: &mut H, n: usize, what: &str| {
        let live = Arc::clone(&live);
        wait_until(h, what, move |_| live.watches(ResourceKind::Job) == n);
    };
    runs(&mut h, 1, "one for all namespaces");
    set_scope(&mut h, three());
    runs(&mut h, 3, "one for each namespace");
    set_scope(&mut h, scope(&["checkout", "payments"]));
    runs(&mut h, 2, "the old three stopped");
    running(&mut h).shell.go(NavItem::Nodes);
    runs(&mut h, 0, "none on another screen");
}

#[test]
fn the_lists_header_and_footer_line_up_with_what_is_beside_them() {
    // derived: the owner's report of 2026-12-05. The header's count ends where the rows' counts end
    // (8 points inside the row), and the footer's words share the button's centre line.
    let mut h = pods(None);
    h.key_press(Key::N);
    frames(&mut h, 4);
    let row = h.get_by_role_and_label(Role::CheckBox, "checkout").rect();
    let header = h.get_by_label("3 of 4 in scope").rect();
    assert!((header.right() - (row.right() - 8.0)).abs() <= 1.0);
    let words = h
        .get_by_label("Ticking changes what KubeCortex AI watches")
        .rect();
    let button = h
        .get_by_role_and_label(Role::Button, "All namespaces")
        .rect();
    assert!((words.center().y - button.center().y).abs() <= 1.0);
}

#[test]
fn the_select_all_box_says_when_only_some_pods_are_ticked() {
    // derived: the owner's request of 2026-12-05 (a partly selected state for select-all boxes).
    let mut h = pods(None);
    let says = |h: &H| {
        let all = h.get_by_role_and_label(Role::CheckBox, "Select all");
        all.accesskit_node().toggled()
    };
    assert_eq!(says(&h), Some(Toggled::False));
    h.get_by_label("Select checkout-1").click();
    frames(&mut h, 3);
    assert_eq!(says(&h), Some(Toggled::Mixed));
    h.get_by_label("Select all").click();
    frames(&mut h, 3);
    assert_eq!(says(&h), Some(Toggled::True));
}

// derived: the Wave 20 keys keep working (Esc closes the list, then leaves the field), also while a
// slow cluster has not answered the tick. The tick replaces the field, so Esc is pressed after each
// number of frames in which the keyboard may be on its way.
#[test]
fn esc_leaves_the_field_while_the_ticked_namespace_is_still_connecting() {
    for gap in 1..8 {
        let silent = NamespaceFault::Silent(Gate::default());
        let mut h = open(
            vec2(1024.0, 800.0),
            WindowButtons::Right,
            scenario(Some(("monitoring", silent))),
        );
        h.key_press(Key::N);
        frames(&mut h, 4);
        h.get_by_role_and_label(Role::CheckBox, "monitoring")
            .click();
        frames(&mut h, gap);
        h.key_press(Key::Escape);
        frames(&mut h, 2);
        assert!(
            !has_label(&h, "Ticking changes what KubeCortex AI watches"),
            "the list is closed, {gap} frames after the tick"
        );
        h.key_press(Key::Escape);
        frames(&mut h, 2);
        assert!(
            h.ctx.memory(|m| m.focused().is_none()),
            "the field is left, {gap} frames after the tick"
        );
    }
}
