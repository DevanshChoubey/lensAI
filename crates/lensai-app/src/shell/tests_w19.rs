//! UI tests for the Wave 19 chrome: sidebar counts (U9), the sidebar dropped on Home and Settings
//! (U11), the status bar's freshness (U18), the icon sidebar (U21) and the tab cross's hit area
//! (U28). provenance: derived from design/mock/index.html, block "Wave 19 (2026-12-01)" and
//! design/mock/NOTES.md rows U9, U11, U18, U21 and U28, with the mock's fictional names.

use super::chrome::{self, NavCount};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use lensai_core::{Freshness, NamespacePhase, ResultScope, Snapshot};
use std::time::{Duration, UNIX_EPOCH};

fn t0() -> SystemTime {
    // 2001-09-09 01:46:40 UTC, derived by hand from 1_000_000_000 s after the epoch.
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

struct Rig {
    shell: Shell,
    contexts: Vec<ContextView>,
    current: Option<ContextId>,
    scope: NamespaceScope,
    namespaces: Option<QueryResult<Vec<NamespaceRow>>>,
    frame: chrome::Frame,
    /// Whether the screen draws a freshness state in its header row.
    header: bool,
}

impl Rig {
    fn new() -> Self {
        let info = ContextInfo {
            id: ContextId("staging-eu".to_owned()),
            cluster: "staging-eu".to_owned(),
            server: "https://10.4.0.1:6443".to_owned(),
            user: "demo".to_owned(),
            namespace: None,
            source: "~/.kube/config".into(),
            is_current: false,
        };
        let row = NamespaceRow {
            name: "payments".to_owned(),
            phase: NamespacePhase::Active,
            created: None,
        };
        Self {
            shell: Shell::new(),
            contexts: vec![ContextView::from_info(
                0,
                &info,
                false,
                RailStatus::not_opened(),
            )],
            current: Some(info.id),
            scope: NamespaceScope::All,
            namespaces: Some(QueryResult::Value(Snapshot {
                value: vec![row],
                freshness: Freshness::Live,
                scope: ResultScope::Complete,
            })),
            frame: chrome::Frame::default(),
            header: false,
        }
    }
}

fn harness(rig: Rig) -> Harness<'static, Rig> {
    harness_tall(rig, 700.0)
}

/// A window tall enough to show the whole sidebar, Collapse button included (it sits after the
/// last group, below the fold of a short window, as the mock says).
fn harness_tall(rig: Rig, height: f32) -> Harness<'static, Rig> {
    Harness::builder()
        .with_size(egui::vec2(1100.0, height))
        .build_ui_state(
            |ui, r: &mut Rig| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                chrome::publish(ui.ctx(), r.frame.clone());
                let view = ShellView {
                    contexts: &r.contexts,
                    current: r.current.as_ref(),
                    scope: &r.scope,
                    namespaces: r.namespaces.as_ref(),
                    now: t0(),
                    zone: ClockZone::Utc,
                };
                let header = r.header;
                let namespaces = r.namespaces.as_ref();
                r.shell.show(ui, &view, |ui, ctx| {
                    if header {
                        ctx.list_freshness_line(ui, namespaces, ("namespace", "namespaces"), None);
                    } else {
                        ui.label("content slot");
                    }
                });
            },
            rig,
        )
}

fn count(total: Option<usize>, bad: usize, total_of: &str, bad_of: &str) -> NavCount {
    NavCount {
        total,
        bad,
        total_of: total_of.to_owned(),
        bad_of: bad_of.to_owned(),
    }
}

// U9: the mock's `W19_BAD.pods` says "15" with "4 not ready" in the tooltip. The count is its own
// labelled widget, and the row keeps its name.
#[test]
fn a_row_shows_a_total_and_a_bad_count_and_says_what_they_count() {
    let mut rig = Rig::new();
    rig.frame.counts = vec![(
        NavItem::Pods,
        count(Some(15), 4, "pods in the namespaces shown", "not ready"),
    )];
    let h = harness(rig);
    h.get_by_label("15 pods in the namespaces shown, 4 not ready");
    h.get_by_label("Pods");
}

// U9: "An empty pod list now shows 0, not 15."
#[test]
fn an_empty_list_shows_zero_and_no_red_count() {
    let mut rig = Rig::new();
    rig.frame.counts = vec![(
        NavItem::Pods,
        count(Some(0), 0, "pods in the namespaces shown", "not ready"),
    )];
    let h = harness(rig);
    h.get_by_label("0 pods in the namespaces shown");
}

// U9: "Problems ●5 is the mock's fixed Problems count (no total is shown, as before)".
#[test]
fn problems_shows_a_red_count_and_no_total() {
    let mut rig = Rig::new();
    rig.shell.set_problem_count(Some(5));
    let h = harness(rig);
    h.get_by_label("5 problems");
}

// Wave 18 rule kept: no count yet is never a 0 and draws no count.
#[test]
fn problems_with_no_count_draws_none() {
    let h = harness(Rig::new());
    assert!(h.query_by_label("0 problems").is_none());
    assert!(h.query_by_label("5 problems").is_none());
}

// U11: "Home and Settings drop the cluster sidebar".
// Changed in Wave 28 (was `home_and_settings_drop_the_sidebar_but_keep_the_rail`, whose last line
// found the rail's tile `staging-eu: not opened`). derived: Wave 28 mock, owner approved
// 2026-12-06: the rail is gone; with the sidebar dropped the bar's search (Ctrl K) is still drawn,
// and it lists the contexts.
#[test]
fn home_and_settings_drop_the_sidebar_and_keep_the_bar_search() {
    let mut rig = Rig::new();
    rig.frame.hide_sidebar = true;
    let h = harness(rig);
    assert!(h.query_by_label("Switch context (C)").is_none());
    assert!(h.query_by_label("Pods").is_none());
    h.get_by_label("Search pods, kinds, commands");
}

#[test]
fn a_cluster_screen_keeps_the_sidebar() {
    let h = harness(Rig::new());
    h.get_by_label("Switch context (C)");
    h.get_by_label("Pods");
}

// U18 (owner decision 4): the status bar shows freshness only when the header does not.
#[test]
fn the_header_state_is_recorded_for_the_status_bar() {
    let mut h = harness(Rig::new());
    h.run();
    assert!(!chrome::header_has_state(&h.ctx));
    h.state_mut().header = true;
    h.run();
    assert!(chrome::header_has_state(&h.ctx));
    h.state_mut().header = false;
    h.run();
    assert!(!chrome::header_has_state(&h.ctx));
}

// U21: the Collapse button folds the sidebar to icons and the Expand button brings it back; the
// Ctrl+B key does the same through the app (`app/hints/tests.rs`).
#[test]
fn the_collapse_and_expand_buttons_toggle_the_icon_sidebar() {
    let mut h = harness_tall(Rig::new(), 2400.0);
    assert!(!h.state().shell.sidebar_icons());
    h.get_by_label("Sidebar: icons only").click();
    h.run();
    assert!(h.state().shell.sidebar_icons());
    // The rows are still there, as icons with their names for the screen reader.
    h.get_by_label("Pods");
    h.get_by_label("Sidebar: show labels").click();
    h.run();
    assert!(!h.state().shell.sidebar_icons());
}

// U21: the key toggles the layout (the app hands `Ctrl+B` to the shell as a tab key).
#[test]
fn the_sidebar_key_toggles_the_layout() {
    let mut h = harness(Rig::new());
    h.state_mut().shell.tab_key(TabKey::ToggleSidebar, 0.0);
    h.run();
    assert!(h.state().shell.sidebar_icons());
    h.state_mut().shell.tab_key(TabKey::ToggleSidebar, 0.0);
    h.run();
    assert!(!h.state().shell.sidebar_icons());
}

// U21: "red counts ride on the icons".
#[test]
fn the_icon_sidebar_keeps_the_red_count_in_the_name() {
    let mut rig = Rig::new();
    rig.shell.sidebar = chrome::SidebarLayout::Icons;
    rig.shell.set_problem_count(Some(5));
    let h = harness(rig);
    h.get_by_label("Sidebar: show labels");
    h.get_by_label("Problems");
}

// U21: the icon column is 52 px wide, the mock's `grid-template-columns:72px 52px 1fr`.
// Changed in Wave 28 (the row started right of the 72 px rail): derived: Wave 28 mock, owner
// approved 2026-12-06: the rail is gone, so the 52 px column is the window's first; inside
// kittest's 8 px margin a row lies within 8..60.
#[test]
fn the_icon_sidebar_is_52_points_wide() {
    let mut rig = Rig::new();
    rig.shell.sidebar = chrome::SidebarLayout::Icons;
    let h = harness(rig);
    let rect = h.get_by_label("Pods").rect();
    assert!(rect.width() < 52.0, "a row is {} wide", rect.width());
    assert!(rect.left() >= 8.0, "a row starts inside the window");
    assert!(rect.right() <= 60.0, "a row ends inside the 52 px column");
}

// U28: "Tab and dock-tab x get 24 px hit areas".
#[test]
fn a_tab_cross_has_a_24_point_hit_area() {
    let h = harness(Rig::new());
    let rect = h.get_by_label("Close tab Namespaces").rect();
    assert!(
        (rect.width() - 24.0).abs() < 0.5 && (rect.height() - 24.0).abs() < 0.5,
        "the cross is {} by {}",
        rect.width(),
        rect.height()
    );
}

// Decision 3: a protected context carries a neutral strip across the top of the content; an
// unprotected one has none.
#[test]
fn a_protected_context_has_the_strip_and_an_unprotected_one_does_not() {
    let mut rig = Rig::new();
    let mut h = harness(Rig::new());
    h.run_steps(3);
    assert!(
        h.query_all_by_label_contains("is protected. Changes go through a pull request")
            .next()
            .is_none()
    );
    if let Some(c) = rig.contexts.first_mut() {
        c.protected = true;
    }
    let mut h = harness(rig);
    h.run_steps(3);
    h.get_by_label(
        "staging-eu is protected. Changes go through a pull request, so nothing is applied from here.",
    );
}
