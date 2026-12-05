//! UI tests for Wave 28: no cluster rail, and the window buttons in a pill at the top right.
//!
//! provenance: derived: Wave 28 mock, owner approved 2026-12-06 (block "Wave 28 (2026-12-06)" in
//! `design/mock/index.html`, compared with its `rail` and `wos` mock states). The window is the
//! sidebar and the content (`.win{grid-template-columns:232px 1fr}`); clusters are switched with
//! the card (and C), Alt+1..9, Ctrl K and the grouped tabs, never a new list; Home and the SRE twin
//! sit under "Go to"; Settings and Theme sit in a slim row pinned to the sidebar's bottom; the
//! window buttons are Minimise, Maximise and Close in one pill at the right end of the top bar on
//! Linux and Windows, and macOS keeps the system's buttons at the top left of the sidebar.

use super::chrome::{self, TwinCount};
use super::window_frame::{self, Platform};
use super::*;
use egui::Rect;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use lensai_core::OpenCount;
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

// derived: Wave 28 mock (`renderNav`): "Home, across clusters" and "SRE twin" are inserted right
// after the "Go to" row (`.nav-find`), so they sit below it and above the first group's first
// row (Overview), inside the 232 px sidebar. Neither screen is built in the app (the rail drew
// Home disabled, "Not built yet", and the app has no twin screen), so both are drawn off.
#[test]
fn home_and_the_sre_twin_sit_under_go_to() {
    let h = harness(Rig::new());
    let go = rect(&h, "Go to");
    let home = rect(&h, "Home, across clusters");
    let twin = rect(&h, "SRE twin");
    let overview = rect(&h, "Overview");
    assert!(go.bottom() <= home.top() + 0.5, "{go:?} then {home:?}");
    assert!(home.bottom() <= twin.top() + 0.5, "{home:?} then {twin:?}");
    assert!(
        twin.bottom() <= overview.top(),
        "{twin:?} then {overview:?}"
    );
    for r in [home, twin] {
        // The sidebar's padding: 8 (kittest's margin) + 10 = 18, as the card.
        assert!((r.left() - 18.0).abs() < 0.5 && r.right() <= 232.0, "{r:?}");
    }
    for label in ["Home, across clusters", "SRE twin"] {
        assert!(
            h.get_by_label(label).accesskit_node().is_disabled(),
            "{label}"
        );
    }
}

// derived: Wave 28 mock: the twin link shows "its open-incident count" (`twOpen().length`), red
// when one is high severity and the twin is not idle (`idleTw()||!...some(sev==="high")`). The
// figure is the engine's `OpenCount` (rule C5); idle (not started, or paused) it is still drawn,
// never red. With no figure (the app filled none) nothing is drawn.
#[test]
fn the_twin_count_is_the_engines_and_red_only_when_one_is_high() {
    let busy = TwinCount {
        open: OpenCount { total: 6, high: 1 },
        idle: false,
    };
    assert!(busy.is_bad());
    assert_eq!(busy.words(), "6 open incidents, 1 high severity");
    let idle = TwinCount { idle: true, ..busy };
    assert!(!idle.is_bad());
    assert_eq!(
        idle.words(),
        "6 open incidents, 1 high severity, twin not running"
    );
    let calm = TwinCount {
        open: OpenCount { total: 1, high: 0 },
        idle: false,
    };
    assert!(!calm.is_bad());
    assert_eq!(calm.words(), "1 open incident");

    let mut rig = Rig::new();
    rig.frame.twin = Some(busy);
    let h = harness(rig);
    let count = rect(&h, "6 open incidents, 1 high severity");
    let twin = rect(&h, "SRE twin");
    assert!(
        twin.contains_rect(count.shrink(0.5)),
        "{count:?} in {twin:?}"
    );

    let h = harness(Rig::new());
    assert!(h.query_by_label_contains("open incident").is_none());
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
// (centred like the Assistant icon, the last of them, which sits left of the pill). The pill keeps
// the 12 px resize corner clear (`RIGHT_INSET`) and has 3 px of padding, and kittest draws inside
// an 8 px margin, so Close ends at 1100 - 8 - 12 - 3 = 1077.
#[test]
fn the_window_pill_sits_at_the_top_right_in_order() {
    let h = harness(Rig::new());
    let min = rect(&h, "Minimise");
    let max = rect(&h, "Maximise");
    let close = rect(&h, "Close");
    let assistant = rect(&h, "Assistant");
    for r in [min, max, close] {
        assert!((r.width() - 34.0).abs() < 0.5, "{r:?}");
        assert!((r.height() - 28.0).abs() < 0.5, "{r:?}");
        assert!(
            (r.center().y - assistant.center().y).abs() < 0.5,
            "{r:?} is not on the bar's row ({assistant:?})"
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
    assert!(assistant.right() <= min.left(), "{assistant:?} {min:?}");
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
// 72 px the rail used to give them. With the sidebar dropped (Settings, U11) or folded to its
// 52 px icons (U21), the bar starts under them, so its first control (the tab group's label)
// starts right of x 72.
#[test]
fn on_macos_the_bar_keeps_clear_of_the_system_buttons() {
    let mut dropped = Rig::on(Platform::MacOs);
    dropped.frame.hide_sidebar = true;
    let mut icons = Rig::on(Platform::MacOs);
    icons.shell.sidebar = chrome::SidebarLayout::Icons;
    for (what, rig) in [("dropped", dropped), ("icons", icons)] {
        let h = harness(rig);
        let first = h.get_by_label_contains("Cluster staging-eu, ").rect();
        assert!(first.left() >= 72.0, "{what}: {first:?}");
    }
    // Linux draws its own buttons at the right, so nothing is kept clear at the left.
    let mut linux = Rig::new();
    linux.frame.hide_sidebar = true;
    let h = harness(linux);
    let first = h.get_by_label_contains("Cluster staging-eu, ").rect();
    assert!(first.left() < 72.0, "{first:?}");
}
