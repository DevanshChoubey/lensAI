//! UI tests for the tab bar (UXR-T1 to T9 in `docs/plans/ux-recheck.md`), with `egui_kittest`
//! over the mock's fictional names. provenance: derived from the UX recheck table (2026-11-30)
//! and the mock's `renderTabs`, `closeTabs` and tab menu in `design/mock/index.html`.

use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_core::{Freshness, NamespacePhase, ResultScope, Snapshot};
use std::time::{Duration, UNIX_EPOCH};

fn t0() -> SystemTime {
    // 2001-09-09 01:46:40 UTC, derived by hand from 1_000_000_000 s after the epoch.
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn context(name: &str) -> ContextView {
    let info = ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.4.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    };
    ContextView::from_info(0, &info, false, RailStatus::not_opened())
}

pub(super) struct Fixture {
    pub(super) shell: Shell,
    contexts: Vec<ContextView>,
    pub(super) current: Option<ContextId>,
    scope: NamespaceScope,
    namespaces: Option<QueryResult<Vec<NamespaceRow>>>,
    pub(super) events: Vec<ShellEvent>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let row = |name: &str| NamespaceRow {
            name: name.to_owned(),
            phase: NamespacePhase::Active,
            created: None,
        };
        Self {
            shell: Shell::new(),
            contexts: vec![context("staging-eu"), context("edge-lab")],
            current: Some(ContextId("staging-eu".to_owned())),
            scope: NamespaceScope::All,
            namespaces: Some(QueryResult::Value(Snapshot {
                value: vec![row("payments")],
                freshness: Freshness::Live,
                scope: ResultScope::Complete,
            })),
            events: Vec::new(),
        }
    }

    /// A shell with these screens open as kept tabs, the first selected.
    pub(super) fn with_tabs(items: &[NavItem]) -> Self {
        let mut f = Self::new();
        f.shell = Shell::with_tabs(items);
        f
    }
}

pub(super) fn harness(fixture: Fixture) -> Harness<'static, Fixture> {
    harness_sized(fixture, 1100.0)
}

pub(super) fn harness_sized(fixture: Fixture, width: f32) -> Harness<'static, Fixture> {
    Harness::builder()
        .with_size(egui::vec2(width, 700.0))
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
                let events = f.shell.show(ui, &view, |ui, ctx| {
                    if ctx.has_tab() {
                        ui.label("content slot");
                    } else {
                        ctx.empty_sheet(ui);
                    }
                });
                f.events.extend(events);
            },
            fixture,
        )
}

// UXR-T1: "Every tab has a cross, always visible". Pods is neither selected nor hovered.
#[test]
fn every_tab_has_a_close_cross_not_only_the_selected_one() {
    let h = harness(Fixture::new());
    h.get_by_label("Close tab Namespaces");
    h.get_by_label("Close tab Pods");
}

// UXR-T1: "The last tab can be closed too. With no tabs open, the sheet shows 'No open tabs'".
#[test]
fn the_last_tab_can_be_closed_and_the_sheet_says_no_open_tabs() {
    let mut h = harness(Fixture::new());
    h.get_by_label("Close tab Namespaces").click();
    h.run();
    h.get_by_label("Close tab Pods").click();
    h.run();
    assert_eq!(h.state().shell.tabs(), Vec::<NavItem>::new());
    assert!(!h.state().shell.has_tab());
    h.get_by_label("No open tabs");
    assert!(h.query_by_label("content slot").is_none());
    assert!(
        h.state()
            .events
            .contains(&ShellEvent::TabClosed(NavItem::Pods))
    );
}

// UXR-T1: "Closing the active tab selects its right neighbour, or the left one when it was last."
#[test]
fn closing_the_active_tab_selects_its_right_neighbour() {
    let tabs = [NavItem::Namespaces, NavItem::Pods, NavItem::Events];
    let mut h = harness(Fixture::with_tabs(&tabs));
    h.get_by_label("Pods tab").click();
    h.run();
    h.state_mut().events.clear();
    h.get_by_label("Close tab Pods").click();
    h.run();
    assert_eq!(h.state().shell.current(), NavItem::Events);
    assert_eq!(
        h.state().events,
        vec![
            ShellEvent::TabClosed(NavItem::Pods),
            ShellEvent::NavSelected(NavItem::Events)
        ]
    );
}

#[test]
fn closing_the_active_last_tab_selects_its_left_neighbour() {
    let tabs = [NavItem::Namespaces, NavItem::Pods, NavItem::Events];
    let mut h = harness(Fixture::with_tabs(&tabs));
    h.get_by_label("Events tab").click();
    h.run();
    h.get_by_label("Close tab Events").click();
    h.run();
    assert_eq!(h.state().shell.current(), NavItem::Pods);
}

// UXR-T1: "Middle click closes a tab."
#[test]
fn a_middle_click_closes_a_tab() {
    let mut h = harness(Fixture::new());
    h.get_by_label("Pods tab")
        .click_button(egui::PointerButton::Middle);
    h.run();
    assert_eq!(h.state().shell.tabs(), &[NavItem::Namespaces]);
    assert_eq!(h.state().shell.current(), NavItem::Namespaces);
}

// UXR-T1 (empty state, mock `SCREENS.notabs`): the sheet offers the recently closed tabs, Go to
// and Reopen closed tab; a closed tab's button brings it back.
#[test]
fn the_empty_sheet_reopens_a_recently_closed_tab() {
    let mut h = harness(Fixture::new());
    h.get_by_label("Close tab Namespaces").click();
    h.run();
    h.get_by_label("Close tab Pods").click();
    h.run();
    h.get_by_label("Go to Ctrl K");
    h.get_by_label("Reopen Namespaces").click();
    h.run();
    assert_eq!(h.state().shell.tabs(), &[NavItem::Namespaces]);
    assert_eq!(h.state().shell.current(), NavItem::Namespaces);
    h.get_by_label("content slot");
}

// UXR-T1 (empty sheet): the recently closed buttons and the Go to / Reopen closed tab row sit
// centred under "No open tabs", not at its left edge.
#[test]
fn the_empty_sheet_centres_its_button_rows() {
    let mut h = harness(Fixture::new());
    h.get_by_label("Close tab Namespaces").click();
    h.run();
    h.get_by_label("Close tab Pods").click();
    h.run();
    h.run_steps(3);
    let centre = h.get_by_label("No open tabs").rect().center().x;
    let mid = |a: &str, b: &str| {
        let left = h.get_by_label(a).rect().left();
        let right = h.get_by_label(b).rect().right();
        f32::midpoint(left, right)
    };
    let recent = mid("Reopen Pods", "Reopen Namespaces");
    let keys = mid("Go to Ctrl K", "Reopen closed tab Ctrl Shift T");
    assert!(
        (recent - centre).abs() < 2.0,
        "recent row {recent}, sheet {centre}"
    );
    assert!(
        (keys - centre).abs() < 2.0,
        "key row {keys}, sheet {centre}"
    );
}
