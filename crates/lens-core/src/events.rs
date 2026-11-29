//! Kubernetes events as rows.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// An event's type. Open Kubernetes string, so it keeps `Other` (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventType {
    /// `Normal`.
    Normal,
    /// `Warning`.
    Warning,
    /// Any other value the server sent, kept as written.
    Other(String),
}

/// One event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRow {
    /// The event's namespace.
    pub namespace: String,
    /// The object the event is about, as (kind, name), for example (`Pod`, `api-1`). The kind is
    /// a free string: events can be about kinds this app does not handle.
    pub involved: (String, String),
    /// Normal or warning.
    pub event_type: EventType,
    /// The machine-readable reason, for example `BackOff`.
    pub reason: String,
    /// The human-readable message.
    pub message: String,
    /// How many times the event repeated.
    pub count: u32,
    /// When it first happened, if the server said.
    pub first_seen: Option<SystemTime>,
    /// When it last happened, if the server said.
    pub last_seen: Option<SystemTime>,
}

/// One line of the Events screen's "Reasons" panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventReasonCount {
    /// The reason, for example `BackOff`.
    pub reason: String,
    /// How many event objects carry it.
    pub events: u32,
    /// The sum of their `count` fields: how often it happened (the figure the mock shows).
    pub occurrences: u32,
}

/// Counts events per reason (rule C5: the UI never counts). With `warnings_only`, only
/// `Warning` events are counted. Sorted by occurrences, highest first, then by reason (rule A7).
/// Sums saturate rather than wrap.
pub fn reason_counts(rows: &[EventRow], warnings_only: bool) -> Vec<EventReasonCount> {
    let mut by_reason: std::collections::BTreeMap<&str, (u32, u32)> =
        std::collections::BTreeMap::new();
    for row in rows
        .iter()
        .filter(|r| !warnings_only || r.event_type == EventType::Warning)
    {
        let entry = by_reason.entry(row.reason.as_str()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = entry.1.saturating_add(row.count);
    }
    let mut out: Vec<EventReasonCount> = by_reason
        .into_iter()
        .map(|(reason, (events, occurrences))| EventReasonCount {
            reason: reason.to_owned(),
            events,
            occurrences,
        })
        .collect();
    out.sort_by(|a, b| {
        b.occurrences
            .cmp(&a.occurrences)
            .then_with(|| a.reason.cmp(&b.reason))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(reason: &str, event_type: EventType, count: u32) -> EventRow {
        EventRow {
            namespace: "payments".to_owned(),
            involved: ("Pod".to_owned(), "api-1".to_owned()),
            event_type,
            reason: reason.to_owned(),
            message: String::new(),
            count,
            first_seen: None,
            last_seen: None,
        }
    }

    #[test]
    fn reasons_are_summed_and_ordered_by_occurrences() {
        // provenance: derived by hand. BackOff: 200 + 12 = 212 occurrences over 2 events;
        // Scheduled: 1; FailedScheduling: 9. Order: 212, 9, 1.
        let rows = [
            event("BackOff", EventType::Warning, 200),
            event("Scheduled", EventType::Normal, 1),
            event("FailedScheduling", EventType::Warning, 9),
            event("BackOff", EventType::Warning, 12),
        ];
        let counts = reason_counts(&rows, false);
        let got: Vec<(&str, u32, u32)> = counts
            .iter()
            .map(|c| (c.reason.as_str(), c.events, c.occurrences))
            .collect();
        assert_eq!(
            got,
            [
                ("BackOff", 2, 212),
                ("FailedScheduling", 1, 9),
                ("Scheduled", 1, 1)
            ]
        );
    }

    #[test]
    fn warnings_only_drops_normal_events_and_ties_sort_by_reason() {
        // derived by hand: Normal excluded; Alpha and Beta tie at 3 and sort by name.
        let rows = [
            event("Beta", EventType::Warning, 3),
            event("Alpha", EventType::Warning, 3),
            event("Pulled", EventType::Normal, 50),
            event("Odd", EventType::Other("Strange".to_owned()), 70),
        ];
        let counts = reason_counts(&rows, true);
        let names: Vec<&str> = counts.iter().map(|c| c.reason.as_str()).collect();
        assert_eq!(names, ["Alpha", "Beta"]);
    }

    #[test]
    fn counts_saturate_instead_of_wrapping() {
        // derived from rule A8: no wrapping arithmetic on outside data.
        let rows = [
            event("Big", EventType::Warning, u32::MAX),
            event("Big", EventType::Warning, 5),
        ];
        assert_eq!(reason_counts(&rows, false)[0].occurrences, u32::MAX);
    }
}
