//! provenance: derived from the UX recheck table (`docs/plans/ux-recheck.md`, UXR-T1, T3 to T7,
//! 2026-11-30) and the mock's tab operations (`closeTabs`, `reopenTab`, `cycleTab`, `moveTab`,
//! `orderPinned`, `renderTabs` in `design/mock/index.html`). Each expected value is worked out by
//! hand from those rules in the test's comment.

use super::*;
use NavItem::{Deployments, Events, Namespaces, Nodes, Overview, Pods, Problems};

fn set(items: &[NavItem]) -> TabSet {
    TabSet::of(items)
}

// T1: [Namespaces, Pods, Events], Pods active; Pods closes, so Events (its right neighbour) takes
// its place at index 1.
#[test]
fn closing_the_active_tab_selects_the_right_neighbour() {
    let mut s = set(&[Namespaces, Pods, Events]);
    s.select(Pods);
    let done = s.close(Pods);
    assert_eq!(
        done,
        Closing::Closed {
            closed: vec![Pods],
            selected: Some(Events)
        }
    );
    assert_eq!(s.active(), Some(Events));
}

// T1: the active tab is last; index 2 is past the end of [Namespaces, Pods], so min(2, 1) = 1:
// Pods, the left neighbour.
#[test]
fn closing_the_active_last_tab_selects_the_left_neighbour() {
    let mut s = set(&[Namespaces, Pods, Events]);
    s.select(Events);
    s.close(Events);
    assert_eq!(s.active(), Some(Pods));
}

// T1: closing a tab that is not active leaves the selection alone.
#[test]
fn closing_another_tab_keeps_the_selection() {
    let mut s = set(&[Namespaces, Pods, Events]);
    let done = s.close(Events);
    assert_eq!(
        done,
        Closing::Closed {
            closed: vec![Events],
            selected: None
        }
    );
    assert_eq!(s.active(), Some(Namespaces));
}

// T1: the last tab can be closed; then nothing is active.
#[test]
fn the_last_tab_can_be_closed() {
    let mut s = set(&[Pods]);
    s.close(Pods);
    assert_eq!(s.tabs(), &[] as &[OpenTab]);
    assert_eq!(s.active(), None);
}

// T6: "Ctrl+W on it says 'Pinned: unpin to close'": a pinned tab is not closed.
#[test]
fn a_pinned_tab_is_not_closed() {
    let mut s = set(&[Overview, Pods]);
    s.toggle_pin(Overview);
    assert_eq!(s.close(Overview), Closing::Pinned);
    assert_eq!(s.items(), vec![Overview, Pods]);
}

// T4: Close others, Close tabs to the right and Close all keep pinned tabs.
#[test]
fn the_bulk_closes_keep_pinned_tabs() {
    let mut s = set(&[Overview, Namespaces, Pods, Events, Nodes]);
    s.toggle_pin(Overview);
    s.close_others(Pods);
    assert_eq!(s.items(), vec![Overview, Pods]);
    assert_eq!(s.active(), Some(Pods));

    let mut s = set(&[Overview, Namespaces, Pods, Events, Nodes]);
    s.toggle_pin(Overview);
    s.select(Nodes);
    // Nodes is to the right of Pods and active, so Pods is selected first (mock `tabcloseright`).
    s.close_right(Pods);
    assert_eq!(s.items(), vec![Overview, Namespaces, Pods]);
    assert_eq!(s.active(), Some(Pods));

    let mut s = set(&[Overview, Namespaces, Pods]);
    s.toggle_pin(Overview);
    s.select(Pods);
    s.close_all();
    assert_eq!(s.items(), vec![Overview]);
    // The active tab closed; index min(2, 0) = 0 is the pinned Overview.
    assert_eq!(s.active(), Some(Overview));
}

// T3: Ctrl+Shift+T reopens the last closed tab where it was (index 1) and selects it.
#[test]
fn reopen_puts_the_last_closed_tab_back_where_it_was() {
    let mut s = set(&[Namespaces, Pods, Events]);
    s.close(Pods);
    s.close(Events);
    assert_eq!(s.closed(), vec![Pods, Events]);
    assert_eq!(s.reopen(None), Some(Events));
    // Events was closed from [Namespaces, Events] (Pods had gone already) at index 1, so it goes
    // back at 1; then Pods, closed from index 1 of the full strip, goes back at 1.
    assert_eq!(s.items(), vec![Namespaces, Events]);
    assert_eq!(s.reopen(None), Some(Pods));
    assert_eq!(s.items(), vec![Namespaces, Pods, Events]);
    assert_eq!(s.active(), Some(Pods));
    assert_eq!(s.reopen(None), None);
}

// T3: "a session stack of 20": 21 closes keep the last 20; the first one is gone.
#[test]
fn the_closed_stack_keeps_twenty() {
    let mut s = set(&[]);
    for _ in 0..21 {
        s.navigate(Pods, true);
        s.close(Pods);
    }
    assert_eq!(s.closed().len(), CLOSED_KEPT);
    assert_eq!(CLOSED_KEPT, 20);
}

// T3: Ctrl+Tab and Ctrl+Shift+Tab wrap round: from the last, next is the first; from the first,
// previous is the last.
#[test]
fn cycling_wraps_round() {
    let mut s = set(&[Namespaces, Pods, Events]);
    s.select(Events);
    assert_eq!(s.cycle(true), Some(Namespaces));
    assert_eq!(s.cycle(false), Some(Events));
    assert_eq!(s.cycle(false), Some(Pods));
    assert_eq!(set(&[]).cycle(true), None);
}

// T3: Ctrl+1…8 picks tab N, Ctrl+9 the last tab; a number past the end does nothing.
#[test]
fn a_number_picks_a_tab_and_nine_the_last() {
    let mut s = set(&[Namespaces, Pods, Events]);
    assert_eq!(s.select_index(1), Some(Pods));
    assert_eq!(s.select_index(5), None);
    assert_eq!(s.active(), Some(Pods));
    assert_eq!(s.select_last(), Some(Events));
}

// T7: Ctrl+Shift+PgUp/PgDn moves the active tab; pinned tabs stay in front of unpinned ones.
#[test]
fn moving_a_tab_never_crosses_the_pinned_group() {
    let mut s = set(&[Overview, Namespaces, Pods]);
    s.toggle_pin(Overview);
    s.select(Namespaces);
    assert!(!s.move_active(false));
    assert!(s.move_active(true));
    assert_eq!(s.items(), vec![Overview, Pods, Namespaces]);
    assert!(!s.move_active(true));
    // A drag of Pods to index 0 stops at 1, the first unpinned place.
    assert!(!s.move_to(1, 0));
    assert!(s.move_to(2, 0));
    assert_eq!(s.items(), vec![Overview, Namespaces, Pods]);
}

// T6: pinning moves a tab in front of the unpinned ones, each group keeping its order, and keeps a
// preview tab.
#[test]
fn pinning_moves_the_tab_to_the_front_and_keeps_it() {
    let mut s = set(&[Namespaces, Pods]);
    s.navigate(Events, false);
    assert!(s.get(Events).is_some_and(|t| t.preview));
    assert!(s.toggle_pin(Events));
    assert_eq!(s.items(), vec![Events, Namespaces, Pods]);
    assert!(s.get(Events).is_some_and(|t| t.pinned && !t.preview));
    assert!(!s.toggle_pin(Events));
    assert_eq!(s.items(), vec![Events, Namespaces, Pods]);
}

// T5: navigating opens a preview tab, and the next navigation replaces it in place instead of
// adding one; an open screen is only selected.
#[test]
fn navigation_reuses_the_preview_tab() {
    let mut s = set(&[Namespaces, Pods]);
    s.navigate(Events, false);
    s.navigate(Deployments, false);
    assert_eq!(s.items(), vec![Namespaces, Pods, Deployments]);
    assert!(s.get(Deployments).is_some_and(|t| t.preview));
    s.navigate(Pods, false);
    assert_eq!(s.active(), Some(Pods));
    s.navigate(Problems, false);
    assert_eq!(s.items(), vec![Namespaces, Pods, Problems]);
}

// T5: a kept preview tab (used, double-clicked) is not replaced; Ctrl+click adds a kept tab and
// leaves the preview tab.
#[test]
fn a_kept_or_ctrl_clicked_tab_is_not_replaced() {
    let mut s = set(&[Namespaces]);
    s.navigate(Events, false);
    assert!(s.keep(Events));
    assert!(!s.keep(Events));
    s.navigate(Pods, false);
    assert_eq!(s.items(), vec![Namespaces, Events, Pods]);
    s.navigate(Nodes, true);
    assert_eq!(s.items(), vec![Namespaces, Events, Pods, Nodes]);
    assert!(s.get(Pods).is_some_and(|t| t.preview));
    assert!(s.get(Nodes).is_some_and(|t| !t.preview));
}

// T9: a context opened for the first time starts with the tabs on show but no closed history.
#[test]
fn a_fresh_copy_has_the_tabs_but_no_history() {
    let mut s = set(&[Namespaces, Pods]);
    s.close(Pods);
    let copy = s.fresh_copy();
    assert_eq!(copy.items(), vec![Namespaces]);
    assert_eq!(copy.closed(), Vec::new());
}
