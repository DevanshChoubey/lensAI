//! Wave 22 Y1 to Y3 and N7: the one top bar. The widths are the task's (1024, 1250, 1300, 1440 and
//! 1600 px); in the mock the field once spilled over the Live pill at about 1300 px.
//!
//! provenance: derived from NOTES "Wave 22" Y1 to Y3 and the mock's Wave 22 block ("Live · 15 pods",
//! Overview "Live" alone, "under 1240 px it shrinks to its namespace token and the pill to 'Live'").

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui::{Rect, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use lensai_api::{FixtureBackend, Scenario, SettingsStore, Step, fixture_epoch};
use lensai_core::{NamespacePhase, PodPhase, ReadyCount, ResultScope, Settings, WindowButtons};
use std::time::Duration;

type H = Harness<'static, App>;

pub(super) const WIDTHS: [f32; 5] = [1024.0, 1250.0, 1300.0, 1440.0, 1600.0];
const LONG_NS: &str = "payments-reconciliation-batch-workers-eu-west";

pub(super) fn context(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://api.example.com:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

/// 120 pods in a namespace with a long name; `dropped` ends the watch, so the list is stale.
fn scenario(dropped: bool) -> Scenario {
    let created = fixture_epoch().checked_sub(Duration::from_hours(1));
    let pods = (0..120)
        .map(|n| PodRow {
            namespace: LONG_NS.to_owned(),
            name: format!("reconcile-{n}"),
            phase: PodPhase::Running,
            status: "Running".to_owned(),
            ready: ReadyCount { ready: 1, total: 1 },
            restarts: 0,
            node: None,
            created,
        })
        .collect();
    let mut steps = vec![Step::Rows(pods, ResultScope::Complete)];
    if dropped {
        steps.push(Step::Dropped);
    }
    let namespaces = vec![NamespaceRow {
        name: LONG_NS.to_owned(),
        phase: NamespacePhase::Active,
        created,
    }];
    Scenario {
        pods: steps,
        namespaces: vec![Step::Rows(namespaces, ResultScope::Complete)],
        ..Scenario::default()
    }
}

/// Two contexts with open tabs, the second on Pods; window buttons at the right end.
fn pods(width: f32, dropped: bool) -> H {
    let settings = Settings {
        window_buttons: WindowButtons::Right,
        ..Settings::default()
    };
    let backend = FixtureBackend::new(vec![
        (context("prod-payments"), scenario(false)),
        (context("staging-eu"), scenario(dropped)),
    ]);
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        ..Services::default()
    };
    let clock = Arc::new(TestClock::default());
    let app = App::with_services(Arc::new(backend), clock, Arc::new(|| {}), services)
        .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, vec2(width, 800.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    for key in [egui::Key::Num1, egui::Key::Num2] {
        h.key_press_modifiers(egui::Modifiers::ALT, key);
        wait_until(&mut h, "the namespaces", |h| {
            h.query_all_by_label_contains("Cluster ").next().is_some()
        });
        h.run_steps(4);
    }
    let Mode::Running(running) = &mut h.state_mut().mode else {
        panic!("the app is unavailable");
    };
    running.shell.go(NavItem::Pods);
    let state = if dropped {
        "Stale since"
    } else {
        "Live, watching"
    };
    wait_until(&mut h, "the pods", |h| has_label(h, state));
    h.run_steps(4);
    h
}

/// What is drawn in the bar, by name. A tab or group label may be scrolled out of the strip; the
/// part of it that shows ends where the strip does.
fn in_bar(h: &H) -> Vec<(String, Rect)> {
    let bar = h.get_by_label("Search pods, kinds, commands").rect();
    let edge = |name: &str| h.query_all_by_label_contains(name).next().map(|n| n.rect());
    let strip_start = edge("Scroll tabs left").map_or(0.0, |r| r.right());
    let strip_end = edge("Scroll tabs right")
        .or_else(|| edge("All tabs, "))
        .map_or(f32::INFINITY, |r| r.left());
    h.query_all(egui_kittest::kittest::By::new().predicate(|_| true))
        .filter_map(|node| {
            let access = node.accesskit_node();
            access.raw_bounds()?;
            let rect = node.rect();
            let name = access.label().or_else(|| access.value())?;
            let leaf = matches!(access.role(), Role::Button | Role::Label | Role::TextInput);
            let row = bar.y_range().contains(rect.center().y);
            (leaf && row && rect.left() > 310.0 && rect.height() < 40.0).then_some((name, rect))
        })
        .filter_map(|(name, rect)| {
            let tab = [" tab", "Close tab", "Cluster "]
                .iter()
                .any(|word| name.contains(word));
            if !tab || name.starts_with("All tabs") {
                return Some((name, rect));
            }
            let shown = Rect::from_x_y_ranges(
                rect.left().max(strip_start)..=rect.right().min(strip_end),
                rect.y_range(),
            );
            (shown.width() > 0.0).then_some((name, shown))
        })
        .collect()
}

pub(super) fn assert_no_overlap(h: &H, what: &str) {
    let width = h.ctx.content_rect().width();
    let parts = in_bar(h);
    if !what.ends_with("typing") && !what.ends_with("the list open") {
        // The tabs stay in reach. Only while the field is in use may it take their room.
        assert!(
            parts
                .iter()
                .any(|(name, _)| name.ends_with("Pods tab") || name.starts_with("All tabs")),
            "{what}: {parts:?}"
        );
    }
    for (at, (name, rect)) in parts.iter().enumerate() {
        assert!(rect.right() <= width, "{what}: {name} at {rect} is cut");
        for (other, with) in parts.iter().skip(at + 1) {
            let over = rect.intersect(*with);
            // A tab holds its own cross.
            let nested =
                rect.contains_rect(with.shrink(1.0)) || with.contains_rect(rect.shrink(1.0));
            assert!(
                over.width() <= 1.0 || over.height() <= 1.0 || nested,
                "{what}: {name} at {rect} overlaps {other} at {with}"
            );
        }
    }
}

#[test]
fn nothing_in_the_bar_overlaps_or_is_cut_at_any_width() {
    for width in WIDTHS {
        for dropped in [false, true] {
            let mut h = pods(width, dropped);
            let what = format!("{width} px, dropped {dropped}");
            assert_no_overlap(&h, &what);
            // With a long namespace in scope, and then text in the filter.
            h.get_by_label("Namespaces (N)").click();
            h.run_steps(3);
            assert_no_overlap(&h, &format!("{what}, the list open"));
            h.get_by_role_and_label(Role::CheckBox, LONG_NS).click();
            wait_until(&mut h, "the scope", |h| {
                has_label(h, &format!("Namespace scope: {LONG_NS}"))
            });
            // The rows are read again, and the field with them; a key before that reaches neither.
            let state = if dropped {
                "Stale since"
            } else {
                "Live, watching"
            };
            wait_until(&mut h, "the rows", |h| has_label(h, state));
            // The list stays open for the next tick (Wave 23): Esc closes it, then leaves the field.
            h.run_steps(2);
            for _ in 0..2 {
                h.key_press(egui::Key::Escape);
                h.run_steps(2);
            }
            h.run_steps(4);
            assert_no_overlap(&h, &format!("{what}, scoped"));
            h.key_press(egui::Key::Slash);
            h.run_steps(3);
            h.get_by_label("Filter pods").type_text("reconcile-11");
            h.run_steps(4);
            // reconcile-11 and reconcile-110 to reconcile-119: 11 of 120.
            h.get_by_label("11 of 120");
            assert_no_overlap(&h, &format!("{what}, typing"));
            // A click under the rows leaves the field; the text stays.
            let under = egui::pos2(700.0, 690.0);
            for pressed in [true, false] {
                h.hover_at(under);
                h.event(egui::Event::PointerButton {
                    pos: under,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            h.run_steps(4);
            h.get_by_label("11 of 120");
            assert_no_overlap(&h, &format!("{what}, filtered"));
        }
    }
}

// With the window buttons at the right end (the Windows default) the field sits further left. Its
// list once covered the screen's own toolbar, the note in it ran under "All namespaces", and the
// field's growth pushed the tab on show out of the strip.
#[test]
fn the_fields_list_stays_clear_of_the_toolbar_and_the_tab_on_show_stays_in_the_strip() {
    let mut h = pods(1440.0, false);
    h.key_press(egui::Key::Slash);
    h.run_steps(3);
    h.get_by_label("Filter pods").type_text("payments");
    h.run_steps(40);
    let caret = h.get_by_label("Namespaces (N)").rect();
    let row = h.get_by_role_and_label(Role::CheckBox, LONG_NS).rect();
    assert!((row.right() - caret.right()).abs() < 12.0, "{row} {caret}");
    let note = h
        .get_by_label("Enter scopes to the first match \u{b7} Ticking changes what lensAI watches")
        .rect();
    let all = h
        .query_all_by_role_and_label(Role::Button, "All namespaces")
        .map(|n| n.rect())
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("the list's button");
    assert!(note.right() <= all.left(), "{note} runs under {all}");
    // The long name ends before its count.
    let mut painted = Vec::new();
    for clipped in &h.output().shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            let (at, words) = (t.visual_bounding_rect(), t.galley.text());
            if row.contains(at.center()) && clipped.clip_rect.contains(at.center()) {
                painted.push((words.to_owned(), at));
            }
        }
    }
    let of = |words: &str| painted.iter().rfind(|(w, _)| w == words).map(|(_, r)| *r);
    let count = of("120 pods").expect("the count");
    let name = of(LONG_NS).expect("the name");
    assert!(name.right() < count.left(), "{name} runs over {count}");
    let tab = h.get_by_label("Pods tab").rect();
    let end = h
        .query_by_label("Scroll tabs right")
        .or_else(|| h.query_by_label_contains("All tabs, "))
        .map_or(f32::INFINITY, |n| n.rect().left());
    assert!(tab.left() >= 310.0 && tab.center().x < end, "{tab} {end}");
}
