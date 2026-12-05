//! Wave 21: tabs from several contexts in one strip (X1 to X6). provenance: derived from
//! `design/mock/NOTES.md` "Wave 21: tabs from several clusters at once" (2026-12-01) and the mock's
//! block "Wave 21 (2026-12-01)" in `design/mock/index.html` (`renderTabs`, `switchCtx` and the
//! group menu), with fictional context names. The fixture answers the shell as the app does: a
//! `ContextSelected` event makes that context the current one on the next frame.

use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::time::{Duration, UNIX_EPOCH};

fn t0() -> SystemTime {
    // 2001-09-09 01:46:40 UTC, derived by hand from 1_000_000_000 s after the epoch.
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn view_of(name: &str, protected: bool) -> ContextView {
    let info = ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.4.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    };
    ContextView::from_info(0, &info, protected, RailStatus::not_opened())
}

fn id(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

struct Fixture {
    shell: Shell,
    contexts: Vec<ContextView>,
    current: Option<ContextId>,
    events: Vec<ShellEvent>,
    scope: NamespaceScope,
}

impl Fixture {
    fn new() -> Self {
        let mut shell = Shell::new();
        // The app tells the shell which other contexts still watch; here all of them do.
        shell.set_background(
            BTreeSet::from([id("staging-eu"), id("prod-payments"), id("edge-lab")]),
            BTreeMap::new(),
        );
        Self {
            shell,
            contexts: vec![
                view_of("staging-eu", false),
                view_of("prod-payments", true),
                view_of("edge-lab", false),
            ],
            current: Some(id("staging-eu")),
            events: Vec::new(),
            scope: NamespaceScope::All,
        }
    }
}

fn harness(fixture: Fixture, width: f32) -> Harness<'static, Fixture> {
    Harness::builder()
        .with_size(egui::vec2(width, 700.0))
        .build_ui_state(
            |ui, f: &mut Fixture| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                // The widths below are worked out for a bar with no window buttons in it, on every
                // platform: macOS's frame, whose system draws its own buttons (Wave 28).
                window_frame::publish_platform(ui.ctx(), window_frame::Platform::MacOs);
                let view = ShellView {
                    contexts: &f.contexts,
                    current: f.current.as_ref(),
                    scope: &f.scope,
                    namespaces: None,
                    now: t0(),
                    zone: ClockZone::Utc,
                };
                let events = f.shell.show(ui, &view, |ui, _| {
                    ui.label("content slot");
                });
                for event in &events {
                    if let ShellEvent::ContextSelected(next) = event {
                        f.current = Some(next.clone());
                    }
                }
                f.events.extend(events);
            },
            fixture,
        )
}

/// The app switching to `name`, as it does after a rail click.
fn switch(h: &mut Harness<'static, Fixture>, name: &str) {
    h.state_mut().current = Some(id(name));
    h.run_steps(3);
}

// X1, X3: the startup tabs go to the first context; a second context with no tabs gets its
// Overview in a new group, after the first one's.
#[test]
fn a_context_with_no_tabs_opens_its_overview_in_a_new_group() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    assert_eq!(
        h.state().shell.tabs(),
        vec![NavItem::Namespaces, NavItem::Pods]
    );
    switch(&mut h, "edge-lab");
    assert_eq!(h.state().shell.tabs(), vec![NavItem::Overview]);
    assert_eq!(h.state().shell.current(), NavItem::Overview);
    assert_eq!(
        h.state().shell.tab_contexts(),
        vec![id("staging-eu"), id("edge-lab")]
    );
    h.get_by_label("Cluster staging-eu, 2 tabs");
    h.get_by_label("Cluster edge-lab, 1 tab");
}

// X3: the same screen on two contexts is two tabs; the other context's is named "on <ctx>".
#[test]
fn the_same_screen_on_two_contexts_is_two_tabs() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    switch(&mut h, "edge-lab");
    h.state_mut().shell.go(NavItem::Pods);
    h.run_steps(2);
    h.get_by_label("Pods tab");
    h.get_by_label("Pods tab on staging-eu");
    assert_eq!(
        h.state().shell.tabs_in(&id("staging-eu")),
        vec![NavItem::Namespaces, NavItem::Pods]
    );
    assert_eq!(
        h.state().shell.tabs_in(&id("edge-lab")),
        vec![NavItem::Overview, NavItem::Pods]
    );
}

// X2: clicking a tab of another context shows that context (the app is asked for it) at that
// tab; nothing closes.
#[test]
fn clicking_another_contexts_tab_shows_that_context() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    switch(&mut h, "edge-lab");
    h.state_mut().events.clear();
    h.get_by_label("Namespaces tab on staging-eu").click();
    h.run_steps(3);
    assert_eq!(
        h.state().events[0],
        ShellEvent::ContextSelected(id("staging-eu"))
    );
    assert_eq!(h.state().current, Some(id("staging-eu")));
    assert_eq!(h.state().shell.current(), NavItem::Namespaces);
    assert_eq!(
        h.state().shell.tabs_in(&id("edge-lab")),
        vec![NavItem::Overview]
    );
    assert_eq!(
        h.state().shell.tabs(),
        vec![NavItem::Namespaces, NavItem::Pods]
    );
}

// X3: clicking a context (its group label, or its tile) jumps to the tab last used there.
#[test]
fn showing_a_context_returns_to_its_last_used_tab() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    h.state_mut().shell.go(NavItem::Pods);
    switch(&mut h, "edge-lab");
    h.state_mut().events.clear();
    h.get_by_label("Cluster staging-eu, 2 tabs").click();
    h.run_steps(3);
    assert_eq!(h.state().current, Some(id("staging-eu")));
    assert_eq!(h.state().shell.current(), NavItem::Pods);
}

// X4: right-clicking a group label offers "Show <ctx>" and "Close all <ctx> tabs"; the second
// closes that context's tabs and leaves the others.
#[test]
fn the_group_menu_shows_the_context_or_closes_all_its_tabs() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    switch(&mut h, "edge-lab");
    h.get_by_label("Cluster staging-eu, 2 tabs")
        .click_button(egui::PointerButton::Secondary);
    h.run_steps(2);
    h.get_by_label_contains("Show staging-eu");
    h.get_by_label_contains("Close all staging-eu tabs").click();
    h.run_steps(3);
    assert!(!h.state().shell.has_tabs_in(&id("staging-eu")));
    assert_eq!(h.state().shell.tab_contexts(), vec![id("edge-lab")]);
    assert_eq!(h.state().current, Some(id("edge-lab")));
    assert!(h.query_by_label("Cluster staging-eu, 2 tabs").is_none());
}

// X1: the lock marks a protected context's group (its accessible name does not change; the
// protected strip follows the tab).
#[test]
fn the_protected_strip_follows_the_context_on_show() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    assert!(
        h.query_all_by_label_contains("is protected")
            .next()
            .is_none()
    );
    switch(&mut h, "prod-payments");
    assert!(
        h.query_all_by_label_contains("prod-payments is protected")
            .next()
            .is_some()
    );
    h.get_by_label("Namespaces tab on staging-eu").click();
    h.run_steps(3);
    assert!(
        h.query_all_by_label_contains("is protected")
            .next()
            .is_none()
    );
}

// X5: a context out of view whose watches the app has paused says "paused"; one the app still
// watches does not. The context on show never does.
#[test]
fn a_paused_group_says_so_and_a_live_one_does_not() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    switch(&mut h, "edge-lab");
    h.get_by_label("Cluster staging-eu, 2 tabs");
    h.state_mut()
        .shell
        .set_background(BTreeSet::new(), BTreeMap::from([(id("staging-eu"), t0())]));
    h.run_steps(2);
    h.get_by_label("Cluster staging-eu, 2 tabs, watches paused");
    h.get_by_label("Cluster edge-lab, 1 tab");
    h.state_mut()
        .shell
        .set_background(BTreeSet::from([id("staging-eu")]), BTreeMap::new());
    h.run_steps(2);
    h.get_by_label("Cluster staging-eu, 2 tabs");
}

// X5: the words under the pause name the time it was paused and promise the resume.
#[test]
fn the_pause_tooltip_says_when_and_how_it_resumes() {
    let mut fixture = Fixture::new();
    fixture
        .shell
        .set_background(BTreeSet::new(), BTreeMap::from([(id("staging-eu"), t0())]));
    let group = tabs::GroupBar {
        ctx: Some(id("staging-eu")),
        label: None,
        active: false,
        paused: true,
        paused_since: Some(t0()),
        tabs: &[],
        selected: None,
        can_reopen: false,
    };
    assert_eq!(
        group_strip::paused_tip(&group, ClockZone::Utc),
        "Watches paused at 01:46:40: not viewed for 10 min. They resume when you open one of \
         these tabs."
    );
}

// Closing the last tab of the context on show shows another group's context rather than an empty
// sheet; with no other group the sheet says "No open tabs" (UXR-T1, unchanged).
#[test]
fn closing_a_contexts_last_tab_shows_another_group() {
    let mut h = harness(Fixture::new(), 1300.0);
    h.run_steps(2);
    switch(&mut h, "edge-lab");
    h.state_mut().events.clear();
    h.get_by_label("Close tab Overview").click();
    h.run_steps(3);
    assert!(
        h.state()
            .events
            .contains(&ShellEvent::ContextSelected(id("staging-eu")))
    );
    assert_eq!(h.state().current, Some(id("staging-eu")));
    assert_eq!(
        h.state().shell.tab_contexts(),
        vec![id("staging-eu")],
        "the empty group is gone"
    );
}

// X3: its tile asks for the context on show, which has no tab: its Overview opens in a new group.
#[test]
fn a_tile_click_on_a_context_with_no_tabs_opens_its_overview() {
    let mut f = Fixture::new();
    f.shell.context = Some(id("staging-eu"));
    f.shell.tabs = tab_set::TabSet::of(&[]);
    let mut events = vec![ShellEvent::ContextSelected(id("staging-eu"))];
    f.shell.reopen_empty_context(&mut events);
    assert_eq!(f.shell.tabs(), vec![NavItem::Overview]);
    assert_eq!(events[1], ShellEvent::NavSelected(NavItem::Overview));
}

// The tab API for the right-click menus: open on a context, close others, close to the right,
// close a context's tabs, pin.
#[test]
fn the_tab_api_works_on_a_given_context() {
    let mut shell = Shell::new();
    let mut events = Vec::new();
    shell.sync_context(Some(&id("staging-eu")), &mut events);
    shell.sync_context(Some(&id("edge-lab")), &mut events);
    let staging = id("staging-eu");
    let edge = id("edge-lab");
    // Open in new tab on the other context: a kept tab in its group, and the app is asked to show it.
    let events = shell.open_in_new_tab(&staging, NavItem::Events);
    assert_eq!(events, vec![ShellEvent::ContextSelected(staging.clone())]);
    assert_eq!(
        shell.tabs_in(&staging),
        vec![NavItem::Namespaces, NavItem::Pods, NavItem::Events]
    );
    // Pin, close to the right and close others work on a context out of view.
    assert_eq!(shell.toggle_pin_in(&staging, NavItem::Pods), vec![]);
    assert_eq!(
        shell.tabs_in(&staging),
        vec![NavItem::Pods, NavItem::Namespaces, NavItem::Events]
    );
    assert_eq!(shell.close_right_in(&staging, NavItem::Namespaces), vec![]);
    assert_eq!(
        shell.tabs_in(&staging),
        vec![NavItem::Pods, NavItem::Namespaces]
    );
    shell.open_in_new_tab(&staging, NavItem::Nodes);
    assert_eq!(shell.close_others_in(&staging, NavItem::Nodes), vec![]);
    assert_eq!(
        shell.tabs_in(&staging),
        vec![NavItem::Pods, NavItem::Nodes],
        "the pinned tab stays"
    );
    // Open in new tab on the context on show selects it there.
    let events = shell.open_in_new_tab(&edge, NavItem::Nodes);
    assert_eq!(events, vec![ShellEvent::NavSelected(NavItem::Nodes)]);
    assert_eq!(shell.tabs(), vec![NavItem::Overview, NavItem::Nodes]);
    // Closing every tab of the context on show asks for the other group.
    let events = shell.close_context_tabs(&edge);
    assert!(events.contains(&ShellEvent::ContextSelected(staging.clone())));
    assert_eq!(shell.tab_contexts(), vec![staging.clone()]);
    // Showing the context on show, which has no tab now, opens its Overview in a new group.
    assert_eq!(
        shell.show_context(&edge),
        vec![ShellEvent::NavSelected(NavItem::Overview)]
    );
    assert_eq!(shell.tabs_in(&edge), vec![NavItem::Overview]);
    // Showing another context asks the app for it.
    assert_eq!(
        shell.show_context(&staging),
        vec![ShellEvent::ContextSelected(staging.clone())]
    );
}

// X1: the groups keep the order they were opened in, and a group that lost all its tabs and
// comes back goes to the end.
#[test]
fn groups_keep_their_opening_order() {
    let mut shell = Shell::new();
    let mut events = Vec::new();
    let (a, b, c) = (id("staging-eu"), id("prod-payments"), id("edge-lab"));
    for name in [&a, &b, &c] {
        shell.sync_context(Some(name), &mut events);
        shell.commit_order();
    }
    assert_eq!(shell.tab_contexts(), vec![a.clone(), b.clone(), c.clone()]);
    shell.close_context_tabs(&a);
    shell.commit_order();
    shell.sync_context(Some(&a), &mut events);
    shell.commit_order();
    assert_eq!(shell.tab_contexts(), vec![b, c, a]);
}

// X6: inside a group a tab has no colour square and shrinks to 78 points before the strip
// scrolls. Five tabs that would scroll at the old 112 points (560 + 8 + labels) fit in a window
// of 1000 points: the strip has about 380 points to give once the tools (search 290, two icons)
// and the 72 + 232 point sidebars are taken, so only the 78 point minimum can hold them.
#[test]
fn group_tabs_shrink_before_the_strip_scrolls() {
    let mut f = Fixture::new();
    f.shell = Shell::with_tabs(&[
        NavItem::Namespaces,
        NavItem::Pods,
        NavItem::Events,
        NavItem::Nodes,
        NavItem::Overview,
    ]);
    let mut h = harness(f, 1200.0);
    h.run_steps(3);
    assert!(h.query_by_label("Scroll tabs right").is_none());
    for tab in ["Namespaces", "Pods", "Events", "Nodes", "Overview"] {
        let r = h.get_by_label(&format!("{tab} tab")).rect();
        assert!(r.width() >= 78.0, "{tab}: {}", r.width());
        assert!(r.width() <= 170.0, "{tab}: {}", r.width());
    }
}
