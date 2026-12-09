//! UI tests for Wave 28: no cluster rail, and the window buttons in a pill at the top right.
//!
//! provenance: derived: Wave 28 mock, owner approved 2026-12-06 (block "Wave 28 (2026-12-06)" in
//! `design/mock/index.html`, compared with its `rail` and `wos` mock states). The window is the
//! sidebar and the content (`.win{grid-template-columns:232px 1fr}`); clusters are switched with
//! the card (and C), Alt+1..9, Ctrl K and the grouped tabs, never a new list; Settings and Theme
//! sit in a slim row pinned to the sidebar's bottom; the
//! window buttons are Minimise, Maximise and Close in one pill at the right end of the top bar on
//! Linux and Windows, and macOS keeps the system's buttons at the top left of the sidebar.
//!
//! The PR 56 review (derived: owner, 2026-12-06, PR 56 review) added: Home and the SRE twin wait
//! for their screens, and with no context open the sidebar is shown with a "No cluster open" card
//! and no cluster links.

use super::chrome;
use super::window_frame::{self, Platform};
use super::*;
use egui::Rect;
use egui_kittest::{Harness, kittest::Queryable};
use std::time::{Duration, UNIX_EPOCH};

const W: f32 = 1100.0;
const H: f32 = 700.0;

fn t0() -> SystemTime {
    // 2001-09-09 01:46:40 UTC, derived by hand from 1_000_000_000 s after the epoch.
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.4.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    }
}

/// The mock's four contexts (`CONTEXTS`), staging-eu open.
const NAMES: [&str; 4] = ["kind-dev", "staging-eu", "prod-payments", "edge-lab"];

struct Rig {
    shell: Shell,
    contexts: Vec<ContextView>,
    current: Option<ContextId>,
    scope: NamespaceScope,
    frame: chrome::Frame,
    platform: Platform,
    events: Vec<ShellEvent>,
}

impl Rig {
    fn new() -> Self {
        let infos: Vec<_> = NAMES.iter().map(|n| info(n)).collect();
        Self {
            shell: Shell::new(),
            contexts: context_views_of(&infos, |_| (false, RailStatus::not_opened())),
            current: Some(ContextId("staging-eu".to_owned())),
            scope: NamespaceScope::All,
            frame: chrome::Frame::default(),
            platform: Platform::Linux,
            events: Vec::new(),
        }
    }

    fn on(platform: Platform) -> Self {
        Self {
            platform,
            ..Self::new()
        }
    }
}

fn harness(rig: Rig) -> Harness<'static, Rig> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .build_ui_state(
            |ui, r: &mut Rig| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                window_frame::publish_platform(ui.ctx(), r.platform);
                chrome::publish(ui.ctx(), r.frame.clone());
                let view = ShellView {
                    contexts: &r.contexts,
                    current: r.current.as_ref(),
                    scope: &r.scope,
                    namespaces: None,
                    now: t0(),
                    zone: ClockZone::Utc,
                };
                let events = r.shell.show(ui, &view, |ui, _| {
                    ui.label("content slot");
                });
                r.events.extend(events);
            },
            rig,
        );
    h.run_steps(3);
    h
}

fn rect(h: &Harness<'static, Rig>, label: &str) -> Rect {
    h.get_by_label(label).rect()
}

/// Every node whose name names `context`, wherever it is drawn.
fn named(h: &Harness<'static, Rig>, context: &str) -> usize {
    h.query_all_by_label_contains(context).count()
}

// derived: Wave 28 mock: "The rail is gone. The window is the sidebar and the content." No tile
// (named `name: state` as the rail's tooltip) and no Add tile is drawn, and the sidebar's card
// starts at the window's left edge, inside its 10 px padding (`.nav{padding:10px 10px 0 10px}`),
// where the 72 px rail used to be: x 8 (kittest's margin) + 10 = 18.
#[test]
fn no_rail_is_drawn_and_the_sidebar_starts_at_the_window_edge() {
    let h = harness(Rig::new());
    for name in NAMES {
        assert!(
            h.query_by_label(&format!("{name}: not opened")).is_none(),
            "a rail tile for {name}"
        );
    }
    assert!(h.query_by_label("Add").is_none(), "the rail's Add tile");
    let card = rect(&h, "Switch context (C)");
    assert!(
        (card.left() - 18.0).abs() < 0.5,
        "the card starts at {card:?}"
    );
    assert!(card.right() <= 232.0, "the card ends at {card:?}");
}

// derived: Wave 28 mock: "No new cluster list anywhere ... The switcher's list is unchanged." With
// the switcher closed no other context is named anywhere (staging-eu is open and its tabs are the
// only group); the card opens the switcher, which lists all four, and Esc closes it again.
#[test]
fn no_cluster_list_appears_outside_the_switcher() {
    let mut h = harness(Rig::new());
    for other in ["kind-dev", "prod-payments", "edge-lab"] {
        assert_eq!(
            named(&h, other),
            0,
            "{other} is listed outside the switcher"
        );
    }
    h.get_by_label("Switch context (C)").click();
    h.run_steps(2);
    for name in NAMES {
        h.get_by_label(&format!("Switch to {name}"));
    }
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    for other in ["kind-dev", "prod-payments", "edge-lab"] {
        assert_eq!(named(&h, other), 0, "{other} is still listed");
    }
}

// Changed after the PR 56 review (was `home_and_the_sre_twin_sit_under_go_to`, which found both
// links drawn disabled under "Go to"). derived: owner, 2026-12-06, PR 56 review: "Hide the 'Home,
// across clusters' and 'SRE twin' links until those screens exist in the app. Don't draw them
// disabled." Neither screen exists, so neither link is drawn, and "Go to" is followed by the
// first group's first row (Overview).
#[test]
fn home_and_the_sre_twin_are_hidden_until_their_screens_exist() {
    let h = harness(Rig::new());
    for label in ["Home, across clusters", "SRE twin"] {
        assert!(h.query_by_label(label).is_none(), "{label} is drawn");
    }
    assert!(h.query_by_label_contains("open incident").is_none());
    let go = rect(&h, "Go to");
    let overview = rect(&h, "Overview");
    assert!(go.bottom() <= overview.top(), "{go:?} then {overview:?}");
}

// Wave 31 (plan Task 4): the SRE twin is removed, so the sidebar has no "Twin" item and the W key
// reaches no shell event. derived: docs/plans/2026-12-09-sre-agent-design.md section 7 ("Twin
// screens ... removed") and the mock's sidebar, which has no twin link.
//
// Wave 34 split this test: it also asserted that no "SRE agent" item is drawn, which held while
// that screen did not exist. The requirement changed (the SRE agent screen exists, and the mock
// draws its link under Go to), so that one label moved to
// `the_sre_agent_link_sits_under_go_to_in_both_layouts_with_or_without_a_context` below, which
// asserts the opposite with its own provenance. The twin labels stay asserted absent here. W is
// the app's key (keymap `Scope::SreGo`), never the shell's, so the shell still raises no event for
// it; that the app opens the SRE agent on W is asserted in `app/tests_w34_sre.rs`.
#[test]
fn sidebar_has_no_twin_item() {
    let mut h = harness(Rig::new());
    for label in ["Twin", "SRE twin"] {
        assert!(h.query_by_label(label).is_none(), "{label} is drawn");
    }
    assert!(h.query_by_label_contains("Twin").is_none());
    h.key_press(egui::Key::W);
    h.run_steps(2);
    assert!(h.state().events.is_empty(), "{:?}", h.state().events);
}

// derived: mock NOTES nav table + docs/plans/wave-34.md: "SRE agent" sits under Go to in the
// sidebar with the count of issues that need attention, and an amber dot when the agent is paused
// or triage cannot run, in both layouts; it is not a cluster link, so it is drawn with no context
// open too. The mock's `renderNav` override inserts it right after `.nav-find` (Go to), before the
// first group. The count's words are what the app hands in (`NavCount`), here a scripted one.
#[test]
fn the_sre_agent_link_sits_under_go_to_in_both_layouts_with_or_without_a_context() {
    let count = chrome::NavCount {
        total: None,
        bad: 3,
        total_of: String::new(),
        bad_of: "issues need attention".to_owned(),
        warn: Some("paused by you at 08:00:00".to_owned()),
    };
    let frame = chrome::Frame {
        settings_open: false,
        counts: vec![(NavItem::SreAgent, count)],
    };
    let mut h = harness(Rig {
        frame: frame.clone(),
        ..Rig::new()
    });
    let go = rect(&h, "Go to");
    let sre = rect(&h, "SRE agent");
    let overview = rect(&h, "Overview");
    assert!(go.bottom() <= sre.top(), "{go:?} then {sre:?}");
    assert!(sre.bottom() <= overview.top(), "{sre:?} then {overview:?}");
    h.get_by_label("3 issues need attention; paused by you at 08:00:00");
    h.get_by_label("SRE agent").click();
    h.run_steps(2);
    assert_eq!(
        h.state().events,
        vec![ShellEvent::NavSelected(NavItem::SreAgent)]
    );
    h.state_mut().shell.tab_key(TabKey::ToggleSidebar, 0.0);
    h.run();
    assert!(h.state().shell.sidebar_icons());
    let icon = rect(&h, "SRE agent");
    assert!(icon.right() <= 60.0, "{icon:?} is not in the icon column");
    let h = harness(Rig {
        frame,
        ..no_context(Platform::Linux)
    });
    let go = rect(&h, "Go to");
    let sre = rect(&h, "SRE agent");
    assert!(go.bottom() <= sre.top(), "{go:?} then {sre:?}");
}

// derived: Wave 28 mock (`.nav-foot`): Settings (gear and label) at the left and Theme (icon only)
// at the right of one row pinned to the bottom of the sidebar (`position:sticky;bottom:0`), 30 px
// buttons (`height:30px`) with 10 px under them (`padding:8px 0 10px`). The window is 700 high.
#[test]
fn settings_and_theme_sit_in_a_slim_row_at_the_sidebar_bottom() {
    let mut h = harness(Rig::new());
    let settings = rect(&h, "Settings");
    let theme = rect(&h, "Theme");
    for r in [settings, theme] {
        assert!(r.right() <= 232.0, "{r:?} is outside the sidebar");
        assert!(r.height() <= 30.5, "{r:?} is not slim");
        assert!(r.bottom() >= H - 40.0, "{r:?} is not at the bottom");
        assert!(r.bottom() <= H, "{r:?} is off the window");
    }
    assert!((settings.center().y - theme.center().y).abs() < 0.5);
    assert!(settings.right() < theme.left(), "Settings left of Theme");
    assert!(theme.width() < settings.width(), "Theme is an icon alone");
    h.get_by_label("Settings").click();
    h.run_steps(2);
    h.get_by_label("Theme").click();
    h.run_steps(2);
    assert_eq!(
        h.state().events,
        vec![ShellEvent::SettingsRequested, ShellEvent::ThemeToggled]
    );
}

// derived: Wave 28 mock (`.wctl-r`): Minimise, Maximise, Close, in that order, 34 by 28 px each
// with a 2 px gap, in one pill at the right end of the top bar, on the bar's row with its tools
// (centred like the Terminal icon, the last of them, which sits left of the pill; Wave 31: the
// Assistant icon that used to sit there is gone). The pill keeps
// the 12 px resize corner clear (`RIGHT_INSET`) and has 3 px of padding, and kittest draws inside
// an 8 px margin, so Close ends at 1100 - 8 - 12 - 3 = 1077.
#[test]
fn the_window_pill_sits_at_the_top_right_in_order() {
    let h = harness(Rig::new());
    let min = rect(&h, "Minimise");
    let max = rect(&h, "Maximise");
    let close = rect(&h, "Close");
    let last_tool = rect(&h, "Terminal");
    for r in [min, max, close] {
        assert!((r.width() - 34.0).abs() < 0.5, "{r:?}");
        assert!((r.height() - 28.0).abs() < 0.5, "{r:?}");
        assert!(
            (r.center().y - last_tool.center().y).abs() < 0.5,
            "{r:?} is not on the bar's row ({last_tool:?})"
        );
        assert!(r.top() < 60.0, "{r:?} is not at the top");
    }
    assert!(
        (max.left() - min.right() - 2.0).abs() < 0.5,
        "{min:?} {max:?}"
    );
    assert!(
        (close.left() - max.right() - 2.0).abs() < 0.5,
        "{max:?} {close:?}"
    );
    assert!((close.right() - 1077.0).abs() < 0.5, "{close:?}");
    assert!(last_tool.right() <= min.left(), "{last_tool:?} {min:?}");
}

// derived: Wave 28 mock (`wos=mac`): macOS keeps the system's own buttons at the top left of the
// sidebar, above the cluster card (`.nav .wctl`, 34 px strip). The app draws no pill and no dots
// there (the system does), and the card starts below the strip.
#[test]
fn macos_leaves_the_top_of_the_sidebar_to_the_system_buttons() {
    let h = harness(Rig::on(Platform::MacOs));
    for name in ["Close", "Minimise", "Maximise"] {
        assert!(
            h.query_by_label(name).is_none(),
            "{name} is drawn by the app"
        );
    }
    let card = rect(&h, "Switch context (C)");
    assert!(
        card.top() >= 34.0,
        "the card at {card:?} covers the system buttons"
    );
}

// derived: Wave 28 mock, "Keep every keyboard shortcut": Alt+1..9 still switch clusters with the
// rail gone (the shell's own keys; Ctrl+I, Ctrl+, and Ctrl+Shift+L are the app's, tested there).
#[test]
fn alt_numbers_still_switch_clusters() {
    let mut h = harness(Rig::new());
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num4);
    h.run();
    assert_eq!(
        h.state().events,
        vec![ShellEvent::ContextSelected(ContextId(
            "edge-lab".to_owned()
        ))]
    );
}

// derived: Wave 28 mock (`wos=mac`): macOS draws its buttons at the window's top left, in the
// 72 px the rail used to give them. With the sidebar folded to its 52 px icons (U21), the bar
// starts under them, so its first control (the tab group's label) starts right of x 72.
// Changed after the PR 56 review: the sidebar is never dropped any more (derived: owner,
// 2026-12-06, PR 56 review), so the dropped case is gone, and Linux, which keeps nothing clear at
// the left, is compared in the same icon layout.
#[test]
fn on_macos_the_bar_keeps_clear_of_the_system_buttons() {
    let mut mac = Rig::on(Platform::MacOs);
    mac.shell.sidebar = chrome::SidebarLayout::Icons;
    let h = harness(mac);
    let on_mac = h.get_by_label_contains("Cluster staging-eu, ").rect();
    assert!(on_mac.left() >= 72.0, "{on_mac:?}");
    let mut linux = Rig::new();
    linux.shell.sidebar = chrome::SidebarLayout::Icons;
    let h = harness(linux);
    let on_linux = h.get_by_label_contains("Cluster staging-eu, ").rect();
    assert!(on_linux.left() < on_mac.left(), "{on_linux:?} {on_mac:?}");
}

/// A rig with no context open (the launch screen).
fn no_context(platform: Platform) -> Rig {
    Rig {
        current: None,
        ..Rig::on(platform)
    }
}

// derived: owner, 2026-12-06, PR 56 review: with no context open the sidebar is shown; its card
// reads "No cluster open" over "Pick one", and clicking it opens the existing switcher, which
// lists every context. No other cluster list is drawn: before the click no context is named.
#[test]
fn with_no_context_the_card_says_no_cluster_open_and_opens_the_switcher() {
    let mut h = harness(no_context(Platform::Linux));
    h.get_by_label("No cluster open");
    h.get_by_label("Pick one");
    for name in NAMES {
        assert_eq!(named(&h, name), 0, "{name} is listed outside the switcher");
    }
    h.get_by_label("Switch context (C)").click();
    h.run();
    for name in NAMES {
        h.get_by_label(&format!("Switch to {name}"));
    }
}

// derived: owner, 2026-12-06, PR 56 review: "Resource links that need a context: hide them when
// no context is open, rather than greying them out." Every group of the sidebar is a cluster's
// (Cluster, Workloads, Network, Config, ...), so none is drawn; Go to and the bottom row with
// Settings and Theme stay.
#[test]
fn with_no_context_the_links_that_need_one_are_hidden() {
    let h = harness(no_context(Platform::Linux));
    for (group, items) in sidebar::NAV_GROUPS {
        assert!(h.query_by_label(group).is_none(), "{group} is drawn");
        for item in *items {
            let title = item.title();
            assert!(h.query_by_label(title).is_none(), "{title} is drawn");
        }
    }
    h.get_by_label("Go to");
    h.get_by_label("Settings");
    h.get_by_label("Theme");
}

// derived: owner, 2026-12-06, PR 56 review: "keep the macOS strip". With no context open the card
// still starts below the 34 px the system's buttons take.
#[test]
fn with_no_context_macos_keeps_the_strip_above_the_card() {
    let h = harness(no_context(Platform::MacOs));
    let card = rect(&h, "Switch context (C)");
    assert!(
        card.top() >= 34.0,
        "the card at {card:?} covers the system buttons"
    );
}
