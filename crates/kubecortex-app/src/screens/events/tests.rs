//! The Events screen: the whole app over `FixtureBackend` for what the user sees, and the rig for
//! what the screen leaves behind. All rows are fictional (rule E7).
//! provenance: derived from design/mock/index.html (contract, F5: `SCREENS.events`, the Reasons
//! panel, `.notice`, `.empty`) and rules A1, A7, C5, D5. Ages are hand-derived from kubectl's
//! `HumanDuration` (under two minutes it counts seconds: 60s; then whole minutes).

use super::Target;
use super::list::visible;
use super::rig::{Which, has, rig, wait};
use crate::app::tests::{harness_sized, has_label, wait_until};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, Step, fixture_epoch};
use kubecortex_core::{EventRow, EventType, QueryErrorKind, ResultScope};
use std::time::Duration;

type AppH = Harness<'static, crate::app::App>;

const MIN: Duration = Duration::from_mins(1);

fn event(
    (kind, name, ns): (&str, &str, &str),
    event_type: EventType,
    reason: &str,
    count: u32,
    ago: Option<Duration>,
) -> EventRow {
    EventRow {
        namespace: ns.to_owned(),
        involved: (kind.to_owned(), name.to_owned()),
        event_type,
        reason: reason.to_owned(),
        message: format!("{reason} happened"),
        count,
        first_seen: None,
        last_seen: ago.and_then(|d| fixture_epoch().checked_sub(d)),
    }
}

/// The demo staging cluster, on its Events screen, once the watch is live.
fn demo_events() -> AppH {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Events")
        .next()
        .expect("an Events entry in the sidebar")
        .click();
    wait_until(&mut h, "the events", |h| has_label(h, "Reasons"));
    h.run_steps(3);
    h
}

/// The labels of the table's Reason cells (right of the Reasons panel), top to bottom.
fn reason_column(h: &AppH, reasons: &[&str]) -> Vec<String> {
    let mut found: Vec<(f32, String)> = Vec::new();
    for reason in reasons {
        for node in h.query_all_by_label(reason) {
            let rect = node.rect();
            // Below the header: the W14 one-row header moved the table up by about 58 points
            // (the first row's top went from about y 295 to 237), so the old bound of 250 cut
            // the first row off. The one bar of Wave 22 (Y1: "about 45 px more for content") moved it
            // up again. The bound keeps the same meaning: under the header.
            if rect.min.x > 560.0 && rect.min.y > 145.0 {
                found.push((rect.min.y, (*reason).to_owned()));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, reason)| reason).collect()
}

const ALL_REASONS: [&str; 5] = [
    "BackOff",
    "Failed",
    "FailedScheduling",
    "Pulled",
    "ScalingReplicaSet",
];

#[test]
fn events_are_listed_newest_first_with_age_type_object_and_count() {
    let h = demo_events();
    // The staging fixture's events were last seen 1, 2, 3, 3 and 5 minutes before the fixed
    // clock, which is 60s, 2m, 3m, 3m and 5m. The two at 3m are ordered by object name:
    // fraud-score-1 (FailedScheduling) before payments-gateway-... (Pulled).
    assert_eq!(
        reason_column(&h, &ALL_REASONS),
        [
            "BackOff",
            "Failed",
            "FailedScheduling",
            "Pulled",
            "ScalingReplicaSet"
        ]
    );
    for header in ["Last seen", "Type", "Reason", "Object", "Message", "Count"] {
        h.get_by_label(header);
    }
    h.get_by_label("60s");
    h.get_by_label("2m");
    assert_eq!(h.get_all_by_label("3m").count(), 2);
    h.get_by_label("5m");
    assert_eq!(h.get_all_by_label("Warning").count(), 3);
    assert_eq!(h.get_all_by_label("Normal").count(), 2);
    h.get_by_label("Deployment/payments-gateway");
    h.get_by_label("Pod/fraud-score-1");
}

#[test]
fn warnings_only_hides_the_normal_events_and_the_panel_counts_warnings_only() {
    let mut h = demo_events();
    // All: the panel counts every event's occurrences: Pulled 18 and ScalingReplicaSet 1 are in.
    // Once in the panel and once as that event's count.
    assert_eq!(h.get_all_by_label("18").count(), 2);
    h.get_by_label("Warnings").click();
    h.run_steps(3);
    // Warnings: BackOff 212, FailedScheduling 9, Failed 6 (the sum of the count fields of the
    // Warning events with that reason); the Normal reasons are gone from the table and panel.
    assert_eq!(
        reason_column(&h, &ALL_REASONS),
        ["BackOff", "Failed", "FailedScheduling"]
    );
    assert!(h.query_by_label("Pulled").is_none());
    assert!(h.query_by_label("ScalingReplicaSet").is_none());
    assert!(h.query_by_label("18").is_none());
    for count in ["212", "9", "6"] {
        h.get_all_by_label(count)
            .next()
            .expect("a reason count or a table count");
    }
    h.get_by_label("All").click();
    h.run_steps(3);
    // In the panel and in the table.
    assert_eq!(h.get_all_by_label("Pulled").count(), 2);
}

#[test]
fn only_warning_events_in_the_list_is_not_an_empty_list() {
    let normal = event(
        ("Pod", "a", "web"),
        EventType::Normal,
        "Pulled",
        1,
        Some(MIN),
    );
    let mut h = rig(
        Which::Events,
        vec![Step::Rows(vec![normal], ResultScope::Complete)],
        None,
    );
    wait(&mut h, "events", |h| has(h, "Reasons"));
    h.get_by_label("Warnings").click();
    h.run_steps(3);
    h.get_by_label("No warning events");
    assert!(h.query_by_label("No events in this cluster").is_none());
    assert!(h.query_by_label("Count").is_none());
}

#[test]
fn clicking_an_involved_pod_leaves_it_for_the_app_to_open() {
    let rows = vec![
        event(
            ("Pod", "gw-1", "payments"),
            EventType::Warning,
            "BackOff",
            2,
            Some(MIN),
        ),
        event(
            ("Widget", "export", "payments"),
            EventType::Normal,
            "Created",
            1,
            Some(2 * MIN),
        ),
    ];
    let mut h = rig(
        Which::Events,
        vec![Step::Rows(rows, ResultScope::Complete)],
        None,
    );
    wait(&mut h, "events", |h| has(h, "Pod/gw-1"));
    // A kind the app has no screen for (a custom one; Job now has its Wave 4 list) is text: clicking it asks for nothing.
    h.get_by_label("Widget/export").click();
    h.run_steps(2);
    assert_eq!(h.state().events.open, None);
    h.get_by_label("Pod/gw-1").click();
    h.run_steps(2);
    assert_eq!(
        h.state().events.open,
        Some(Target::Pod {
            namespace: "payments".to_owned(),
            name: "gw-1".to_owned()
        })
    );
}

#[test]
fn text_from_the_cluster_is_drawn_without_control_characters() {
    // rule D5: an escape sequence in a message, reason or object never reaches the screen; the
    // printable text around it stays.
    let mut e = event(
        ("Pod", "p\u{1b}[1m", "web"),
        EventType::Warning,
        "Bad\u{7}Reason",
        1,
        Some(MIN),
    );
    e.message = "disk\u{1b}[31m full\nnow".to_owned();
    let mut h = rig(
        Which::Events,
        vec![Step::Rows(vec![e], ResultScope::Complete)],
        None,
    );
    wait(&mut h, "events", |h| has(h, "Reasons"));
    h.get_by_label("disk[31m fullnow");
    h.get_by_label("Pod/p[1m");
    h.get_all_by_label("BadReason").next().expect("the reason");
}

#[test]
fn connecting_forbidden_and_empty_are_their_own_states() {
    let mut h = rig(Which::Events, vec![Step::Hang], None);
    h.run_steps(3);
    // Wave 18: the first read is a skeleton named for what is read, not the old card.
    h.get_by_label("Loading events from lab");
    assert!(h.query_by_label("Reasons").is_none());
    assert!(h.query_by_label_contains("No events").is_none());

    let forbidden = Step::Failed(QueryErrorKind::Forbidden, "events is forbidden".to_owned());
    let mut h = rig(Which::Events, vec![forbidden], None);
    wait(&mut h, "forbidden", |h| {
        has(h, "You cannot list events here")
    });
    assert!(h.query_by_label("Count").is_none());

    let mut h = rig(
        Which::Events,
        vec![Step::Rows(Vec::new(), ResultScope::Complete)],
        None,
    );
    wait(&mut h, "empty", |h| has(h, "No events in this cluster"));
    h.get_by_label_contains("The watch is connected and found none.");
    assert!(h.query_by_label("Reasons").is_none());
}

#[test]
fn a_partial_list_names_what_is_missing_and_still_shows_its_rows() {
    let row = event(
        ("Pod", "a", "web"),
        EventType::Warning,
        "BackOff",
        1,
        Some(MIN),
    );
    let partial = ResultScope::Partial {
        missing: vec!["namespace billing (forbidden)".to_owned()],
    };
    let mut h = rig(Which::Events, vec![Step::Rows(vec![row], partial)], None);
    wait(&mut h, "events", |h| has(h, "Partial list"));
    h.get_by_label("Partial list: 1 could not be read");
    h.get_by_label("namespace billing (forbidden)");
    h.get_by_label("Pod/a");

    // Empty and partial: not "none" (rule A1).
    let partial = ResultScope::Partial {
        missing: vec!["namespace billing (forbidden)".to_owned()],
    };
    let mut h = rig(Which::Events, vec![Step::Rows(Vec::new(), partial)], None);
    wait(&mut h, "empty partial", |h| has(h, "Partial list"));
    h.get_by_label("No events in the namespaces that could be read");
    assert!(h.query_by_label("No events in this cluster").is_none());
}

#[test]
fn a_dropped_watch_keeps_the_rows_and_says_stale() {
    let row = event(
        ("Pod", "a", "web"),
        EventType::Warning,
        "BackOff",
        1,
        Some(MIN),
    );
    let mut h = rig(
        Which::Events,
        vec![Step::Rows(vec![row], ResultScope::Complete), Step::Dropped],
        None,
    );
    wait(&mut h, "stale", |h| has(h, "Stale since"));
    h.get_by_label("Pod/a");
}

// provenance: derived from the ordering stated in the module docs: last seen, newest first;
// unknown last; ties by namespace, object name, kind, reason. Ages: 1m, 1m, 2m and none.
#[test]
fn the_order_is_newest_first_unknown_last_with_a_total_tie_break() {
    let rows = [
        event(("Pod", "z", "a"), EventType::Normal, "R", 1, Some(2 * MIN)),
        event(("Pod", "m", "b"), EventType::Normal, "R", 1, Some(MIN)),
        event(("Pod", "m", "a"), EventType::Normal, "S", 1, Some(MIN)),
        event(("Pod", "a", "a"), EventType::Normal, "R", 1, None),
        event(("Pod", "m", "a"), EventType::Normal, "R", 1, Some(MIN)),
    ];
    let shown = visible(&rows, "", false);
    let key: Vec<_> = shown
        .iter()
        .map(|r| {
            (
                r.namespace.as_str(),
                r.involved.1.as_str(),
                r.reason.as_str(),
            )
        })
        .collect();
    assert_eq!(
        key,
        [
            ("a", "m", "R"),
            ("a", "m", "S"),
            ("b", "m", "R"),
            ("a", "z", "R"),
            ("a", "a", "R")
        ]
    );
}

// provenance: derived from the placeholder text "Filter by reason, object or message" and the
// Warning type of the mock's warning rows.
#[test]
fn the_filter_matches_reason_object_and_message_ignoring_case() {
    let mut a = event(
        ("Pod", "fraud-1", "p"),
        EventType::Warning,
        "FailedScheduling",
        1,
        Some(MIN),
    );
    a.message = "0/4 nodes are available".to_owned();
    let b = event(
        ("Node", "n1", ""),
        EventType::Normal,
        "NodeReady",
        1,
        Some(MIN),
    );
    let rows = [a, b];
    assert_eq!(visible(&rows, "FRAUD", false).len(), 1);
    assert_eq!(visible(&rows, "noderEADY", false).len(), 1);
    assert_eq!(visible(&rows, "0/4 NODES", false).len(), 1);
    assert_eq!(visible(&rows, "  ", false).len(), 2);
    assert_eq!(visible(&rows, "", true).len(), 1);
    assert_eq!(visible(&rows, "node", true).len(), 1);
    assert_eq!(visible(&rows, "zzz", false).len(), 0);
}
