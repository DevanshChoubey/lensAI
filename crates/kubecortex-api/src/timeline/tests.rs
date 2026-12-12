//! Provenance: `derived` from the mock's Timeline (`design/mock/NOTES.md`, "Timeline", and
//! `w40Rows` in `design/mock/index.html`, read 2026-12-12): newest first; events and saved
//! changes merged; ranges 15 min, 1 hour and 6 hours counted back from now; filters namespace,
//! kind and warnings only; the count is rows that pass the filters of the rows in range. Times
//! are worked out by hand from `now`. Names are fictional.

use super::*;
use kubecortex_core::{EventType, ResourceKind};
use std::time::UNIX_EPOCH;

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn ago(mins: u64) -> SystemTime {
    now() - Duration::from_secs(mins * 60)
}

fn event(ns: &str, kind: &str, name: &str, ty: EventType, reason: &str, mins: u64) -> EventRow {
    EventRow {
        namespace: ns.to_owned(),
        involved: (kind.to_owned(), name.to_owned()),
        event_type: ty,
        reason: reason.to_owned(),
        message: format!("{reason} message"),
        count: 1,
        first_seen: Some(ago(mins + 1)),
        last_seen: Some(ago(mins)),
    }
}

fn change(ns: &str, kind: ResourceKind, name: &str, mins: u64) -> StoredChange {
    StoredChange {
        at_ms: u64::try_from(ago(mins).duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap(),
        namespace: Some(ns.to_owned()),
        kind,
        name: name.to_owned(),
        change: ChangeKind::Spec,
        what: "spec.replicas changed".to_owned(),
        diff: Vec::new(),
        by: Some("helm".to_owned()),
    }
}

fn events() -> Vec<EventRow> {
    vec![
        event("payments", "Pod", "pg-1", EventType::Warning, "BackOff", 10),
        event("checkout", "Pod", "co-1", EventType::Normal, "Pulled", 50),
        event("payments", "Pod", "pg-2", EventType::Warning, "Failed", 120),
    ]
}

fn changes() -> Vec<StoredChange> {
    vec![
        change("payments", ResourceKind::Deployment, "pg", 5),
        change("checkout", ResourceKind::ConfigMap, "flags", 180),
    ]
}

fn ids(v: &TimelineView) -> Vec<String> {
    v.rows
        .iter()
        .map(|r| {
            format!(
                "{}:{}",
                r.object_name,
                r.reason.as_deref().unwrap_or("change")
            )
        })
        .collect()
}

fn filter(range: TimelineRange) -> TimelineFilter {
    TimelineFilter {
        range,
        ..TimelineFilter::default()
    }
}

#[test]
fn one_hour_merges_events_and_changes_newest_first() {
    // Hand count: within 60 min are the change at 5, the event at 10 and the event at 50; the
    // events at 120 and the change at 180 are older.
    let v = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &filter(TimelineRange::Hour1),
    );
    assert_eq!(ids(&v), ["pg:change", "pg-1:BackOff", "co-1:Pulled"]);
    assert_eq!(v.in_range, 3);
}

#[test]
fn fifteen_minutes_keeps_only_the_two_newest_rows() {
    let v = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &filter(TimelineRange::Min15),
    );
    assert_eq!(ids(&v), ["pg:change", "pg-1:BackOff"]);
}

#[test]
fn six_hours_adds_what_is_older_than_an_hour() {
    let v = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &filter(TimelineRange::Hours6),
    );
    assert_eq!(
        ids(&v),
        [
            "pg:change",
            "pg-1:BackOff",
            "co-1:Pulled",
            "pg-2:Failed",
            "flags:change"
        ]
    );
}

#[test]
fn namespace_kind_and_warnings_only_narrow_the_rows_and_not_the_count_in_range() {
    let base = filter(TimelineRange::Hours6);
    let ns = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &TimelineFilter {
            namespace: Some("checkout".to_owned()),
            ..base.clone()
        },
    );
    assert_eq!(ids(&ns), ["co-1:Pulled", "flags:change"]);
    assert_eq!(ns.in_range, 5);
    let kind = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &TimelineFilter {
            kind: Some("Pod".to_owned()),
            ..base.clone()
        },
    );
    assert_eq!(ids(&kind), ["pg-1:BackOff", "co-1:Pulled", "pg-2:Failed"]);
    let warn = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &TimelineFilter {
            warnings_only: true,
            ..base
        },
    );
    assert_eq!(ids(&warn), ["pg-1:BackOff", "pg-2:Failed"]);
}

#[test]
fn the_pickers_offer_only_what_the_range_holds() {
    let v = build(
        now(),
        EventsIn { rows: &events() },
        &changes(),
        &filter(TimelineRange::Hour1),
    );
    assert_eq!(v.namespaces, ["checkout", "payments"]);
    assert_eq!(v.kinds, ["Deployment", "Pod"]);
}

#[test]
fn an_event_with_no_time_is_counted_not_placed() {
    let mut e = event("payments", "Pod", "pg-1", EventType::Warning, "BackOff", 1);
    e.first_seen = None;
    e.last_seen = None;
    let v = build(
        now(),
        EventsIn { rows: &[e] },
        &[],
        &filter(TimelineRange::Hours6),
    );
    assert_eq!(v.rows, Vec::new());
    assert_eq!(v.undated_events, 1);
}

#[test]
fn a_change_and_an_event_at_the_same_time_keep_the_change_first_and_the_order_is_stable() {
    let e = event("payments", "Pod", "pg-1", EventType::Normal, "Pulled", 5);
    let c = change("payments", ResourceKind::Deployment, "pg", 5);
    let a = build(
        now(),
        EventsIn {
            rows: std::slice::from_ref(&e),
        },
        std::slice::from_ref(&c),
        &filter(TimelineRange::Hour1),
    );
    let b = build(
        now(),
        EventsIn { rows: &[e] },
        &[c],
        &filter(TimelineRange::Hour1),
    );
    assert_eq!(ids(&a), ["pg:change", "pg-1:Pulled"]);
    assert_eq!(a, b);
}
