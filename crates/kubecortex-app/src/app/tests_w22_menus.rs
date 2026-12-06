//! Wave 22 Y6: right-click menus, the new-tab shortcuts, and a tab of its own for each object.
//!
//! provenance: derived from NOTES "Wave 22" Y6 and the mock's `w22Menu` (labels, order and the
//! Ctrl+click and middle click shortcuts). Object names are the demo fixtures'.

use super::tests::wait_until;
use super::tests_h7_assistant::{frames, running, shown};
use super::tests_w21_isolation::{H, POD, id, pods, staging};
use super::*;
use crate::screens::DetailTab;
use egui::{CursorIcon, Key, Modifiers, PointerButton};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_core::{ObjectRef, ResourceKind};

const OTHER: &str = "checkout-api-7d9f8c6b5-9wq4m";

/// The middle of the first visible text `words`.
fn at(h: &H, words: &str) -> egui::Pos2 {
    h.get_all_by_label(words)
        .find_map(|n| n.accesskit_node().raw_bounds().map(|_| n.rect().center()))
        .expect("drawn")
}

fn press(h: &mut H, words: &str, button: PointerButton, modifiers: Modifiers) {
    let pos = at(h, words);
    h.hover_at(pos);
    h.run_steps(2);
    let event = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    };
    let held = egui::Event::ModifiersChanged(modifiers);
    h.input_mut()
        .events
        .extend([held, event(true), event(false)]);
    h.step();
    h.input_mut()
        .events
        .push(egui::Event::ModifiersChanged(Modifiers::NONE));
    frames(h, 6);
}

pub(super) fn menu(h: &mut H, words: &str) {
    press(h, words, PointerButton::Secondary, Modifiers::NONE);
}

pub(super) fn choose(h: &mut H, words: &str) {
    h.get_by_label_contains(words).click();
    frames(h, 6);
}

/// The pod on show as a whole page, and the label of the active tab.
fn page(h: &mut H) -> (Option<String>, Option<String>) {
    let r = running(h);
    let pod = r.detail.as_ref().filter(|_| r.screens.pods_expanded());
    (pod.map(|d| d.target().name.clone()), r.shell.active_label())
}

fn shows(h: &mut H, pod: &str) {
    let label = format!("Pod: {pod}");
    assert_eq!(page(h), (Some(pod.to_owned()), Some(label)));
}

fn two_pods() -> H {
    let mut h = staging();
    pods(&mut h);
    menu(&mut h, POD);
    choose(&mut h, "Open in new tab");
    shows(&mut h, POD);
    running(&mut h).go(NavItem::Pods);
    frames(&mut h, 6);
    press(&mut h, OTHER, PointerButton::Primary, Modifiers::COMMAND);
    shows(&mut h, OTHER);
    h
}

// Two pods in two tabs each show their own pod: by a click on the tab, and by Ctrl+Tab.
#[test]
fn two_pods_in_two_tabs_each_show_their_own() {
    let mut h = two_pods();
    for pod in [POD, OTHER, POD] {
        h.get_by_label(&format!("Pod: {pod} tab")).click();
        frames(&mut h, 6);
        shows(&mut h, pod);
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::Tab);
    frames(&mut h, 6);
    shows(&mut h, OTHER);
    // A click on the tab already on show keeps its pod.
    h.get_by_label(&format!("Pod: {OTHER} tab")).click();
    frames(&mut h, 6);
    shows(&mut h, OTHER);
    h.get_by_label("Pods tab").click();
    frames(&mut h, 6);
    assert_eq!(page(&mut h), (None, Some("Pods".to_owned())));
}

// They survive a look at another context, and a namespace scope that does not list them.
#[test]
fn an_object_tab_survives_another_context_and_a_scope_change() {
    let mut h = two_pods();
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 6);
    assert_eq!(
        page(&mut h).0,
        None,
        "staging's pod is not shown under prod"
    );
    running(&mut h).open_context(id("staging-eu"));
    frames(&mut h, 6);
    shows(&mut h, OTHER);
    let ctx = h.ctx.clone();
    let scope = NamespaceScope::One("kube-system".to_owned());
    let ui = egui::Ui::new(ctx, egui::Id::new("test"), egui::UiBuilder::new());
    running(&mut h).apply(&ui, ShellEvent::ScopeChanged(scope));
    drop(ui);
    frames(&mut h, 6);
    shows(&mut h, OTHER);
}

// Closing an object's tab and reopening it brings the same pod back.
#[test]
fn a_closed_object_tab_reopens_on_its_own_pod() {
    let mut h = two_pods();
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    frames(&mut h, 6);
    assert_ne!(page(&mut h).0.as_deref(), Some(OTHER));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
    frames(&mut h, 6);
    shows(&mut h, OTHER);
}

// A tab never names an object it does not show: Esc puts the pod beside its list, on the list's tab.
#[test]
fn leaving_the_page_leaves_the_objects_tab() {
    let mut h = two_pods();
    h.key_press(Key::Escape);
    frames(&mut h, 6);
    assert_eq!(page(&mut h), (None, Some("Pods".to_owned())));
    assert!(h.query_by_label(&format!("Pod: {OTHER} tab")).is_none());
    assert!(h.query_by_label(&format!("Pod: {POD} tab")).is_some());
}

// "Open logs in new tab" starts on the logs, and a pod that has a tab is not given a second one.
#[test]
fn logs_open_in_the_pods_own_tab() {
    let mut h = two_pods();
    running(&mut h).go(NavItem::Pods);
    frames(&mut h, 6);
    menu(&mut h, POD);
    choose(&mut h, "Open logs in new tab");
    shows(&mut h, POD);
    let tab = running(&mut h).detail.as_ref().map(PodDetailScreen::tab);
    assert_eq!(tab, Some(DetailTab::Logs));
    assert_eq!(
        running(&mut h).shell.tabs().len(),
        4,
        "Namespaces, Pods, two pods"
    );
}

// The menu has the approved items in order, and a plain Open does what a click does.
#[test]
fn a_pod_rows_menu_is_the_approved_one() {
    let mut h = staging();
    pods(&mut h);
    menu(&mut h, POD);
    let mut last = 0.0;
    for words in [
        &format!("Pod {POD}"),
        "Open",
        "Open in new tab",
        "Open logs in new tab",
        "Copy name",
        "Copy as kubectl",
    ] {
        let found = h
            .get_all_by_label_contains(words)
            .map(|n| n.rect().top())
            .find(|top| *top > last);
        last = found.unwrap_or_else(|| panic!("{words} is below the one before"));
    }
    h.get_all_by_label_contains("  Open")
        .next()
        .expect("Open")
        .click();
    frames(&mut h, 6);
    let r = running(&mut h);
    assert_eq!(
        r.detail.as_ref().map(|d| d.target().name.as_str()),
        Some(POD)
    );
    assert!(
        !r.screens.pods_expanded(),
        "beside the list, as a click opens it"
    );
}

// The arrow keys move in the menu and not in the list behind it; Enter chooses; Esc closes the menu
// and nothing else.
#[test]
fn the_menu_has_the_keys_while_it_is_open() {
    let mut h = staging();
    pods(&mut h);
    menu(&mut h, POD);
    h.key_press(Key::Escape);
    frames(&mut h, 4);
    assert!(h.query_by_label_contains("Copy as kubectl").is_none());
    menu(&mut h, POD);
    for _ in 0..2 {
        h.key_press(Key::ArrowDown);
        h.run_steps(3);
    }
    let focused = h.get_by_label_contains("Open in new tab").is_focused();
    assert!(focused, "two presses down: the second item");
    assert!(running(&mut h).screens.selected_pod().is_none());
    h.key_press(Key::Enter);
    frames(&mut h, 6);
    shows(&mut h, POD);
}

// Other kinds get the same menu and their own tabs: a deployment's page comes back with its tab.
#[test]
fn a_deployment_opens_in_its_own_tab() {
    let mut h = staging();
    running(&mut h).shell.go(NavItem::Deployments);
    wait_until(&mut h, "deployments", |h| shown(h, "checkout-api"));
    press(
        &mut h,
        "checkout-api",
        PointerButton::Middle,
        Modifiers::NONE,
    );
    let wanted = ObjectRef {
        context: id("staging-eu"),
        namespace: Some("checkout".to_owned()),
        kind: ResourceKind::Deployment,
        name: "checkout-api".to_owned(),
    };
    let open = |h: &mut H| running(h).screens.expanded_object(NavItem::Deployments);
    assert_eq!(open(&mut h).as_ref(), Some(&wanted));
    h.get_by_label("Deployments tab").click();
    frames(&mut h, 6);
    assert_eq!(open(&mut h), None, "the list's tab shows the list");
    h.get_by_label("Deployment: checkout-api tab").click();
    frames(&mut h, 6);
    assert_eq!(open(&mut h).as_ref(), Some(&wanted));
}

// Namespace: "Scope to", and "Open in new tab" opens Namespaces at it.
#[test]
fn a_namespaces_menu_scopes_or_opens_it() {
    let mut h = staging();
    pods(&mut h);
    menu(&mut h, "checkout");
    choose(&mut h, "Open in new tab");
    let r = running(&mut h);
    assert_eq!(r.shell.current(), NavItem::Namespaces);
    assert_eq!(r.screens.selected_namespace(), Some("checkout"));
    pods(&mut h);
    menu(&mut h, "checkout");
    choose(&mut h, "Scope to checkout");
    let wanted = NamespaceScope::One("checkout".to_owned());
    assert_eq!(running(&mut h).scope, wanted);
}

// Sidebar item and tab. Changed in Wave 28 (was `sidebar_tabs_and_rail_have_their_menus`; its end
// opened the rail tile's menu and chose "Open Overview in new tab" for prod-payments). derived:
// Wave 28 mock, owner approved 2026-12-06: the rail and its tiles are gone, and no other cluster
// list is drawn, so the tile's menu went with it.
#[test]
fn sidebar_and_tabs_have_their_menus() {
    let mut h = staging();
    menu(&mut h, "Services");
    choose(&mut h, "Open in new tab");
    assert_eq!(
        running(&mut h).shell.tabs(),
        [NavItem::Namespaces, NavItem::Pods, NavItem::Services]
    );
    menu(&mut h, "Services tab");
    for words in [
        "Services on staging-eu",
        "Pin tab",
        "Close tab",
        "Close other tabs",
    ] {
        assert!(
            h.query_all_by_label_contains(words).next().is_some(),
            "{words}"
        );
    }
    choose(&mut h, "Close all staging-eu tabs");
    assert_eq!(running(&mut h).shell.tabs(), []);
}

// Y7: the hand over what acts, the arrow over a control that is off, over plain text and over the
// bar's empty space.
#[test]
fn the_hand_shows_over_what_acts_and_nowhere_else() {
    let mut h = staging();
    pods(&mut h);
    let cursor = |h: &mut H, pos: egui::Pos2| {
        h.hover_at(pos);
        h.run_steps(3);
        h.output().platform_output.cursor_icon
    };
    for acts in ["Pods tab", POD, "Services", "Settings"] {
        let Some(pos) = h
            .query_all_by_label(acts)
            .find_map(|n| n.accesskit_node().raw_bounds().map(|_| n.rect().center()))
        else {
            panic!("{acts} is drawn");
        };
        assert_eq!(cursor(&mut h, pos), CursorIcon::PointingHand, "{acts}");
    }
    // Changed in Wave 28 (was the rail's "Home"), and again after the PR 56 review (derived:
    // owner, 2026-12-06, PR 56 review: the Home link is not drawn until its screen exists): the
    // off control is now the sidebar's Toolbox, whose screen is not built either.
    h.get_by_label("Toolbox").scroll_to_me();
    h.run_steps(3);
    let off = at(&h, "Toolbox");
    assert_eq!(cursor(&mut h, off), CursorIcon::Default, "Toolbox is off");
    let text = at(&h, "Status: staging-eu");
    assert_eq!(cursor(&mut h, text), CursorIcon::Default, "plain text");
    let tab = h.get_by_label("Pods tab").rect();
    let empty = tab.right_center() + egui::vec2(40.0, 0.0);
    assert_eq!(
        cursor(&mut h, empty),
        CursorIcon::Default,
        "the drag region"
    );
}

// A choice about an object of a context that has been left does nothing on the one on show.
#[test]
fn an_object_of_another_context_opens_no_tab() {
    let mut h = staging();
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 4);
    let before = running(&mut h).shell.tabs();
    let pod = ObjectRef {
        context: id("staging-eu"),
        namespace: Some("checkout".to_owned()),
        kind: ResourceKind::Pod,
        name: POD.to_owned(),
    };
    running(&mut h).open_object_tab(NavItem::Pods, &pod, true);
    frames(&mut h, 4);
    assert_eq!(running(&mut h).shell.tabs(), before);
    assert_eq!(page(&mut h).0, None);
}

fn object(h: &mut H, item: NavItem) -> Option<String> {
    let r = running(h);
    r.screens.expanded_object(item).map(|o| o.name)
}

/// Opens the first row of `item`'s list, whose name is `name`, in a tab of its own.
fn own_tab(h: &mut H, item: NavItem, name: &str) {
    running(h).go(item);
    wait_until(h, name, |h| shown(h, name));
    frames(h, 4);
    press(h, name, PointerButton::Middle, Modifiers::NONE);
    assert_eq!(object(h, item).as_deref(), Some(name));
}

// Two objects of two generic lists, which share one state, then a node and a secret: each tab shows
// its own.
#[test]
fn every_kinds_tab_shows_its_own_object() {
    let mut h = staging();
    let all = [
        (NavItem::StatefulSets, "StatefulSet", "fraud-score"),
        (NavItem::Services, "Service", "checkout-api"),
        (NavItem::Nodes, "Node", "ip-10-4-1-21.example.internal"),
        (NavItem::Secrets, "Secret", "checkout-api-tls"),
    ];
    for (item, _, name) in all {
        own_tab(&mut h, item, name);
    }
    for (item, kind, name) in all.into_iter().chain(all) {
        let label = format!("{kind}: {name} tab");
        h.get_by_label(&label).click();
        frames(&mut h, 6);
        assert_eq!(object(&mut h, item).as_deref(), Some(name));
        let active = running(&mut h).shell.active_label();
        assert_eq!(active, Some(format!("{kind}: {name}")));
    }
}

// A scope with no deployment at all: the deployment's tab says what became of it, and is never an
// empty list under the deployment's name.
#[test]
fn an_object_outside_the_scope_is_said_not_to_be_listed() {
    let mut h = staging();
    own_tab(&mut h, NavItem::Deployments, "checkout-api");
    running(&mut h).scope = NamespaceScope::One("kube-system".to_owned());
    running(&mut h).start_deployments();
    wait_until(&mut h, "the answer", |h| {
        shown(h, "checkout-api is no longer listed")
    });
    assert_eq!(
        object(&mut h, NavItem::Deployments).as_deref(),
        Some("checkout-api")
    );
}

// A link Ctrl+clicked as the context changes opens no tab on the other context.
#[test]
fn a_new_tab_asked_for_as_the_context_changes_is_dropped() {
    let mut h = staging();
    running(&mut h).shell.go(NavItem::Overview);
    wait_until(&mut h, "the link", |h| shown(h, "All problems"));
    let pos = at(&h, "All problems");
    super::tests_w21_isolation::middle_click_and_switch(&mut h, pos);
    let r = running(&mut h);
    assert_eq!(r.current, Some(id("prod-payments")));
    assert!(!r.shell.tabs().contains(&NavItem::Problems));
}

/// Where the painted text `words` starts, in the top bar.
fn painted_left(h: &H, words: &str) -> f32 {
    fn find(shape: &egui::Shape, words: &str) -> Option<egui::Rect> {
        if let egui::Shape::Text(t) = shape {
            (t.galley.text() == words).then(|| t.visual_bounding_rect())
        } else if let egui::Shape::Vec(all) = shape {
            all.iter().find_map(|s| find(s, words))
        } else {
            None
        }
    }
    h.output()
        .shapes
        .iter()
        .filter_map(|s| find(&s.shape, words))
        .find(|r| r.max.y < 50.0)
        .expect("painted in the bar")
        .left()
}

// provenance: derived from the approved mock (02-pods and 03-pods-menu-row): the field's "Filter"
// stands in the same place with a row's menu open as without.
#[test]
fn the_fields_text_does_not_move_when_a_menu_opens() {
    let mut h = staging();
    pods(&mut h);
    frames(&mut h, 6);
    let before = painted_left(&h, "Filter");
    menu(&mut h, POD);
    let open = painted_left(&h, "Filter");
    assert!((before - open).abs() < 1.0, "{before} then {open}");
}
