//! UI tests for the shell with `egui_kittest`, over hand-built values with the mock's fictional
//! names. provenance: derived from design/mock/index.html (contract, F5) and rule A2.

use super::*;
use crate::theme;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_core::{
    Freshness, NamespacePhase, QueryError, QueryErrorKind, ResultScope, Snapshot, Target,
};
use std::time::{Duration, UNIX_EPOCH};

fn t0() -> SystemTime {
    // 2001-09-09 01:46:40 UTC, derived by hand from 1_000_000_000 s after the epoch.
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn info(name: &str, server: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: server.to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    }
}

fn status(health: RailHealth, note: &str) -> RailStatus {
    RailStatus {
        health,
        note: note.to_owned(),
    }
}

/// The mock's four contexts with the mock's rail states (`CTX_SEEN`).
fn mock_contexts() -> Vec<ContextView> {
    let rows = [
        (
            "kind-dev",
            "https://127.0.0.1:6443",
            false,
            RailStatus::not_opened(),
        ),
        (
            "staging-eu",
            "https://10.4.0.1:6443",
            false,
            status(RailHealth::Ok, "live"),
        ),
        (
            "prod-payments",
            "https://api.prod.example.com",
            true,
            status(RailHealth::Ok, "live"),
        ),
        (
            "edge-lab",
            "https://10.9.0.1:6443",
            false,
            status(RailHealth::Warn, "signed out"),
        ),
    ];
    let infos: Vec<_> = rows
        .iter()
        .map(|(name, server, ..)| info(name, server))
        .collect();
    let displays: Vec<_> = infos.iter().map(|i| i.display(None)).collect();
    let slots = kubecortex_core::assign_color_slots(&displays);
    infos
        .iter()
        .zip(displays)
        .zip(slots)
        .zip(rows.iter())
        .map(|(((info, display), slot), (_, _, protected, status))| {
            ContextView::from_display(info, display, slot, *protected, status.clone())
        })
        .collect()
}

fn namespaces() -> QueryResult<Vec<NamespaceRow>> {
    let row = |name: &str| NamespaceRow {
        name: name.to_owned(),
        phase: NamespacePhase::Active,
        created: None,
    };
    QueryResult::Value(Snapshot {
        value: vec![row("payments"), row("checkout")],
        freshness: Freshness::Live,
        scope: ResultScope::Complete,
    })
}

struct Fixture {
    shell: Shell,
    contexts: Vec<ContextView>,
    current: Option<ContextId>,
    scope: NamespaceScope,
    namespaces: Option<QueryResult<Vec<NamespaceRow>>>,
    events: Vec<ShellEvent>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            shell: Shell::new(),
            contexts: mock_contexts(),
            current: Some(ContextId("staging-eu".to_owned())),
            scope: NamespaceScope::All,
            namespaces: Some(namespaces()),
            events: Vec::new(),
        }
    }
}

fn harness(fixture: Fixture) -> Harness<'static, Fixture> {
    Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_ui_state(
            |ui, f: &mut Fixture| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                let view = ShellView {
                    contexts: &f.contexts,
                    current: f.current.as_ref(),
                    scope: &f.scope,
                    namespaces: f.namespaces.as_ref(),
                    now: t0(),
                    zone: ClockZone::Utc,
                };
                let events = f.shell.show(ui, &view, |ui, _ctx| {
                    ui.label("content slot");
                });
                f.events.extend(events);
            },
            fixture,
        )
}

/// Opens the switcher from the sidebar's card.
fn open_switcher_by_card(h: &mut Harness<'static, Fixture>) {
    h.get_by_label("Switch context (C)").click();
    h.run_steps(2);
}

/// Whether the switcher's row for `context` holds a label `words` (paired by the label lying
/// inside the row).
fn row_holds(h: &Harness<'static, Fixture>, context: &str, words: &str) -> bool {
    let row = h.get_by_label(&format!("Switch to {context}")).rect();
    h.query_all_by_label(words)
        .any(|n| row.contains_rect(n.rect()))
}

// Changed in Wave 28 (was `rail_shows_every_context_with_its_health_in_words`, over the rail's
// tiles named `name: state[, protected]`). derived: Wave 28 mock, owner approved 2026-12-06: the
// rail is gone and the switcher lists the contexts; each row says the state in words and, for a
// protected context, ", protected" after where it runs (`place_line`, the mock's `sec`).
#[test]
fn the_switcher_shows_every_context_with_its_health_in_words() {
    let mut h = harness(Fixture::new());
    open_switcher_by_card(&mut h);
    assert!(row_holds(&h, "kind-dev", "not opened"));
    assert!(row_holds(&h, "staging-eu", "live"));
    assert!(row_holds(&h, "prod-payments", "live"));
    assert!(row_holds(
        &h,
        "prod-payments",
        "api.prod.example.com, protected"
    ));
    assert!(row_holds(&h, "edge-lab", "signed out"));
}

// Changed in Wave 28 (the rail's tile was the marked one): derived: Wave 28 mock, owner approved
// 2026-12-06: the switcher's row is the list now, and the open context's row is marked current.
#[test]
fn the_open_context_is_marked_current() {
    let mut h = harness(Fixture::new());
    open_switcher_by_card(&mut h);
    let row = h.get_by_label("Switch to staging-eu");
    assert_eq!(
        row.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    let other = h.get_by_label("Switch to kind-dev");
    assert_eq!(
        other.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn alt_2_selects_the_second_context() {
    let mut h = harness(Fixture::new());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    h.run();
    assert_eq!(
        h.state().events,
        vec![ShellEvent::ContextSelected(ContextId(
            "staging-eu".to_owned()
        ))]
    );
}

#[test]
fn alt_9_with_four_contexts_selects_nothing() {
    let mut h = harness(Fixture::new());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num9);
    h.run();
    assert_eq!(h.state().events, Vec::<ShellEvent>::new());
}

// Changed in Wave 28 (was `clicking_a_tile_selects_that_context`, the rail's tile). derived: Wave
// 28 mock, owner approved 2026-12-06: a context is picked in the switcher the card opens.
#[test]
fn clicking_a_switcher_row_selects_that_context() {
    let mut h = harness(Fixture::new());
    open_switcher_by_card(&mut h);
    h.get_by_label("Switch to edge-lab").click();
    h.run();
    assert_eq!(
        h.state().events,
        vec![ShellEvent::ContextSelected(ContextId(
            "edge-lab".to_owned()
        ))]
    );
}

#[test]
fn the_sidebar_header_names_the_context_and_its_server_host() {
    let h = harness(Fixture::new());
    h.get_by_label_contains("10.4.0.1:6443");
}

// provenance: derived from docs/plans/wave-3.md, task O (screen registration): Wave 3 builds
// Deployments, Nodes, Events and Problems on top of Wave 1's Namespaces and Pods. The expected
// lists changed from the Wave 1 ones (Nodes and Deployments moved from disabled to enabled) for
// that reason and no other; Overview, StatefulSets and Secrets stayed disabled.
//
// Wave 4 task Q (docs/plans/wave-4.md) enables Overview, StatefulSets and Secrets with the rest of
// its screens, so those three move to the enabled list. The disabled list now holds three entries
// no Wave 4 task builds: Port forwards, Helm releases and Topology.
//
// Wave 5 step 0 (docs/plans/wave-5.md, "kubecortex-app wiring") builds Port forwards and Terminals as
// placeholder screens, so those two move to the enabled list. The disabled list shrinks to the
// entries no Wave 5 task builds: Helm releases and Topology.
//
// Wave 6 step 0 (docs/plans/wave-6.md, "kubecortex-app wiring") builds Helm releases and Topology as
// placeholder screens, so those two move from the disabled list to the enabled one, for that
// reason and no other. Toolbox and App log are still unbuilt and are now asserted disabled.
#[test]
fn only_the_built_screens_are_enabled_in_the_sidebar() {
    let h = harness(Fixture::new());
    for built in [
        "Namespaces",
        "Pods",
        "Nodes",
        "Deployments",
        "Events",
        "Problems",
        "Overview",
        "StatefulSets",
        "Secrets",
        "Port forwards",
        "Terminals",
        "Helm releases",
        "Topology",
    ] {
        assert!(
            !h.get_by_label(built).accesskit_node().is_disabled(),
            "{built}"
        );
    }
    // Changed in Wave 36 (derived: design/mock/NOTES.md "F7: no greyed-out "later" placeholders
    // (2026-12-09)", and rule F7: a control the app cannot perform is not shown): Toolbox and App
    // log have no screen, so the sidebar no longer draws them dimmed; it does not draw them.
    for not_built in ["Toolbox", "App log"] {
        assert!(h.query_by_label(not_built).is_none(), "{not_built}");
    }
}

#[test]
fn opening_a_sidebar_entry_selects_it_and_adds_a_tab() {
    let mut h = harness(Fixture::new());
    // Close the selected Namespaces tab (Pods takes over), then open Namespaces from the sidebar.
    h.get_by_label("Close tab Namespaces").click();
    h.run();
    assert_eq!(h.state().shell.tabs(), &[NavItem::Pods]);
    assert_eq!(h.state().shell.current(), NavItem::Pods);
    h.state_mut().events.clear();
    h.get_by_label("Namespaces").click();
    h.run();
    assert_eq!(h.state().shell.current(), NavItem::Namespaces);
    assert_eq!(
        h.state().shell.tabs(),
        &[NavItem::Pods, NavItem::Namespaces]
    );
    assert_eq!(
        h.state().events,
        vec![ShellEvent::NavSelected(NavItem::Namespaces)]
    );
}

#[test]
fn the_content_slot_draws_below_the_tab_bar() {
    let h = harness(Fixture::new());
    h.get_by_label("content slot");
}

#[test]
fn the_scope_chip_lists_namespaces_and_reports_a_pick() {
    let mut h = harness(Fixture::new());
    h.get_by_label("Namespace scope: All namespaces").click();
    h.run();
    h.get_by_label("checkout");
    h.get_by_label("payments").click();
    h.run();
    assert_eq!(
        h.state().events,
        vec![ShellEvent::ScopeChanged(NamespaceScope::One(
            "payments".to_owned()
        ))]
    );
}

#[test]
fn the_scope_chip_shows_the_current_namespace() {
    let mut f = Fixture::new();
    f.scope = NamespaceScope::One("checkout".to_owned());
    let h = harness(f);
    h.get_by_label("Namespace scope: checkout");
}

#[test]
fn a_failed_namespace_list_is_not_shown_as_an_empty_list() {
    let mut f = Fixture::new();
    f.namespaces = Some(QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: None,
            kind: "Namespace".to_owned(),
            name: None,
        },
        message: "namespaces is forbidden".to_owned(),
    }));
    let mut h = harness(f);
    h.get_by_label_contains("Namespace scope:").click();
    h.run();
    h.get_by_label_contains("cannot be listed");
}

/// Draws just the freshness line for `result`.
fn line_harness(
    result: Option<QueryResult<Vec<u8>>>,
    since: Option<SystemTime>,
    now: SystemTime,
) -> Harness<'static, ()> {
    Harness::builder()
        .with_size(egui::vec2(900.0, 80.0))
        .build_ui(move |ui| {
            if !crate::test_support::ready(ui.ctx()) {
                return;
            }
            let opts = FreshnessOpts {
                now,
                zone: ClockZone::Utc,
                what: "pods",
                rows: "pods",
                connecting_since: since,
                reduce_motion: true,
                partial_note: true,
                reading_again: None,
            };
            freshness_line(ui, &theme::Palette::light(), result.as_ref(), &opts);
        })
}

fn value(freshness: Freshness, scope: ResultScope) -> QueryResult<Vec<u8>> {
    QueryResult::Value(Snapshot {
        value: Vec::new(),
        freshness,
        scope,
    })
}

#[test]
fn the_line_draws_each_state_in_words() {
    let later = t0() + Duration::from_mins(4);
    line_harness(
        Some(value(Freshness::Live, ResultScope::Complete)),
        None,
        later,
    )
    .get_by_label("Live, watching pods");
    line_harness(
        Some(value(
            Freshness::Stale { since: t0() },
            ResultScope::Complete,
        )),
        None,
        later,
    )
    .get_by_label_contains("Stale since 01:46:40 (4 min)");
    line_harness(
        Some(value(
            Freshness::Snapshot { at: t0() },
            ResultScope::Complete,
        )),
        None,
        later,
    )
    .get_by_label_contains("Snapshot taken 01:46:40");
    let down = QueryResult::Error(QueryError {
        kind: QueryErrorKind::ConnectionFailed,
        target: Target {
            context: ContextId("edge-lab".to_owned()),
            namespace: None,
            kind: "Pod".to_owned(),
            name: None,
        },
        message: "connection refused".to_owned(),
    });
    line_harness(Some(down), None, later).get_by_label_contains("Disconnected. connection refused");
}

#[test]
fn the_line_says_connecting_and_then_that_nothing_answered() {
    line_harness(None, None, t0()).get_by_label("Connecting");
    line_harness(None, Some(t0()), t0() + Duration::from_secs(42))
        .get_by_label_contains("Connecting for 42s No answer from the API server yet");
    let early = line_harness(None, Some(t0()), t0() + Duration::from_secs(5));
    early.get_by_label("Connecting for 5s");
}

#[test]
fn the_line_names_what_a_partial_result_misses() {
    line_harness(
        Some(value(
            Freshness::Live,
            ResultScope::Partial {
                missing: vec!["kube-system".to_owned()],
            },
        )),
        None,
        t0(),
    )
    .get_by_label_contains("Partial: kube-system");
}

// provenance: derived from design/mock/index.html: the badge is the first letters of the first two
// words of the name (`short:"KD"` for `kind-dev`).
#[test]
fn badges_use_the_first_letters_of_the_first_two_words() {
    assert_eq!(short_name("kind-dev"), "KD");
    assert_eq!(short_name("staging-eu"), "SE");
    assert_eq!(short_name("prod-payments"), "PP");
    assert_eq!(short_name("edge-lab"), "EL");
    assert_eq!(short_name("minikube"), "MI");
    assert_eq!(short_name("a"), "A");
    assert_eq!(short_name(""), "");
}

// provenance: derived from design/mock/index.html (changed in Wave 7 close-out U3, with the
// reason in the commit): context colours are one of 8 slots chosen from the name, and a slot
// already taken moves to the next free one, so the four mock contexts never share a colour. The
// earlier test pinned colours by list position, which the mock no longer does.
// derived: the `CONTEXTS` array in design/mock/index.html gives kind-dev #2B6390 (blue),
// staging-eu #1C7550 (green), prod-payments #A3166F (magenta), edge-lab #9A5C06 (orange), listed
// in that order; the demo backend lists them in that order too.
#[test]
fn the_four_demo_contexts_have_the_mocks_colours() {
    let views = mock_contexts();
    let got: Vec<_> = views.iter().map(|v| (v.name.as_str(), v.color)).collect();
    assert_eq!(
        got,
        vec![
            ("kind-dev", egui::Color32::from_rgb(0x2B, 0x63, 0x90)),
            ("staging-eu", egui::Color32::from_rgb(0x1C, 0x75, 0x50)),
            ("prod-payments", egui::Color32::from_rgb(0xA3, 0x16, 0x6F)),
            ("edge-lab", egui::Color32::from_rgb(0x9A, 0x5C, 0x06)),
        ]
    );
}

#[test]
fn context_colours_are_distinct_and_come_from_the_slot_palette() {
    let views = mock_contexts();
    assert_eq!(views.len(), 4);
    for (i, a) in views.iter().enumerate() {
        assert!(theme::CONTEXT_COLORS.contains(&a.color));
        for b in views.iter().skip(i + 1) {
            assert_ne!(a.color, b.color, "{} and {}", a.name, b.name);
        }
    }
}

// provenance: derived from the brief of Wave 7 close-out U3 and design/mock/index.html (`full`,
// `region`): an EKS ARN context shows the cluster name, the region as its second line, the
// initials of the cluster name, and keeps the ARN for hover. 111122223333 is AWS's documentation
// account id.
#[test]
fn an_eks_arn_context_view_shows_the_cluster_name_region_and_keeps_the_arn() {
    let arn = "arn:aws:eks:eu-west-1:111122223333:cluster/staging-eu";
    let info = info(
        arn,
        "https://ABCDEF0123456789.gr7.eu-west-1.eks.amazonaws.com",
    );
    let display = info.display(None);
    let view = ContextView::from_display(&info, display, 1, false, RailStatus::not_opened());
    assert_eq!(view.name, "staging-eu");
    assert_eq!(view.place, "eu-west-1");
    assert_eq!(view.full, arn);
    assert_eq!(view.short, "SE");
}

mod ux;
