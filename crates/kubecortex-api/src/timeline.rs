//! The Timeline (Wave 40): the cluster's events and the spec and status changes the app saw,
//! merged newest first. This module only merges, cuts by time and filters (rule C5); the events
//! are the API server's own and are not stored, the changes come from the saved history
//! (`history_store`). Nothing here holds a Secret value: a Secret change is key names and sizes.

use crate::changes_log::{ChangeKind, DiffLine};
use crate::history_store::{StoreStatus, StoredChange};
use kubecortex_core::{EventRow, EventType};
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

/// How far back the Timeline looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimelineRange {
    /// The last 15 minutes.
    Min15,
    /// The last hour.
    #[default]
    Hour1,
    /// The last 6 hours. Events reach back about an hour, so only saved changes go further.
    Hours6,
}

impl TimelineRange {
    /// Every range, shortest first.
    pub const ALL: [Self; 3] = [Self::Min15, Self::Hour1, Self::Hours6];

    /// The span.
    #[must_use]
    pub fn span(self) -> Duration {
        match self {
            Self::Min15 => Duration::from_mins(15),
            Self::Hour1 => Duration::from_hours(1),
            Self::Hours6 => Duration::from_hours(6),
        }
    }

    /// The label on its button.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Min15 => "15 min",
            Self::Hour1 => "1 hour",
            Self::Hours6 => "6 hours",
        }
    }

    /// The span in words, for sentences.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Min15 => "15 minutes",
            Self::Hour1 => "1 hour",
            Self::Hours6 => "6 hours",
        }
    }
}

/// What the Timeline shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimelineFilter {
    /// Only this namespace.
    pub namespace: Option<String>,
    /// Only this kind (as written on the rows, for example `Pod`).
    pub kind: Option<String>,
    /// Only Warning events.
    pub warnings_only: bool,
    /// How far back.
    pub range: TimelineRange,
}

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineKind {
    /// An event from the API server.
    Event,
    /// A saved change under `spec` (or a `ConfigMap`'s data, or a Secret's key names and sizes).
    Spec,
    /// A saved change under `status`.
    Status,
}

/// One row of the Timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineRow {
    /// Stable for the row, for expanding its diff.
    pub id: String,
    /// When: the event's last time, or when the app saw the change.
    pub at: SystemTime,
    /// What it is.
    pub kind: TimelineKind,
    /// Whether it is a Warning event.
    pub warning: bool,
    /// The object's namespace.
    pub namespace: Option<String>,
    /// The object's kind as written.
    pub object_kind: String,
    /// The object's name.
    pub object_name: String,
    /// The event's reason, for an event.
    pub reason: Option<String>,
    /// One line: the event's message, or what changed.
    pub summary: String,
    /// How many times the event repeated.
    pub count: u32,
    /// The field manager that wrote a change; `None` for an event or when no entry covers it.
    pub by: Option<String>,
    /// The changed fields; empty for an event.
    pub diff: Vec<DiffLine>,
}

/// The Timeline for a filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineView {
    /// The rows that pass the filter, newest first.
    pub rows: Vec<TimelineRow>,
    /// How many rows the range holds before the other filters.
    pub in_range: usize,
    /// Namespaces among the rows in range, sorted, for the picker.
    pub namespaces: Vec<String>,
    /// Kinds among the rows in range, sorted, for the picker.
    pub kinds: Vec<String>,
    /// Events that carry no time and so cannot be placed.
    pub undated_events: usize,
    /// The saved history's state; `None` until it has been read.
    pub store: Option<StoreStatus>,
    /// The oldest saved change, when there is one.
    pub saved_since: Option<SystemTime>,
    /// Bytes the saved history uses.
    pub store_bytes: u64,
    /// The most bytes it may use.
    pub store_cap_bytes: u64,
}

/// The events a Timeline is built from.
#[derive(Debug, Clone, Copy)]
pub struct EventsIn<'a> {
    /// The events the API server gave.
    pub rows: &'a [EventRow],
}

fn event_id(e: &EventRow, at: SystemTime) -> String {
    let secs = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "e|{}|{}|{}|{}|{secs}",
        e.namespace, e.involved.0, e.involved.1, e.reason
    )
}

fn event_row(e: &EventRow, at: SystemTime) -> TimelineRow {
    TimelineRow {
        id: event_id(e, at),
        at,
        kind: TimelineKind::Event,
        warning: e.event_type == EventType::Warning,
        namespace: Some(e.namespace.clone()).filter(|n| !n.is_empty()),
        object_kind: e.involved.0.clone(),
        object_name: e.involved.1.clone(),
        reason: Some(e.reason.clone()),
        summary: e.message.clone(),
        count: e.count,
        by: None,
        diff: Vec::new(),
    }
}

fn change_row(c: &StoredChange) -> TimelineRow {
    TimelineRow {
        id: format!(
            "c|{}|{}|{}|{}|{:?}",
            c.at_ms,
            c.namespace.as_deref().unwrap_or(""),
            c.kind,
            c.name,
            c.change
        ),
        at: c.at(),
        kind: match c.change {
            ChangeKind::Status => TimelineKind::Status,
            ChangeKind::Spec | ChangeKind::Warning => TimelineKind::Spec,
        },
        warning: false,
        namespace: c.namespace.clone(),
        object_kind: c.kind.to_string(),
        object_name: c.name.clone(),
        reason: None,
        summary: c.what.clone(),
        count: 1,
        by: c.by.clone(),
        diff: c.diff.clone(),
    }
}

/// Merges `events` and `changes`, keeps what is within `filter.range` of `now`, then applies the
/// other filters. Newest first; ties keep a change before an event, then order by id (rule A7).
#[must_use]
pub fn build(
    now: SystemTime,
    events: EventsIn<'_>,
    changes: &[StoredChange],
    filter: &TimelineFilter,
) -> TimelineView {
    let from = now.checked_sub(filter.range.span());
    let within = |at: SystemTime| from.is_none_or(|f| at >= f) && at <= now;
    let mut undated = 0;
    let mut all: Vec<TimelineRow> = Vec::new();
    for e in events.rows {
        match e.last_seen.or(e.first_seen) {
            Some(at) if within(at) => all.push(event_row(e, at)),
            Some(_) => {}
            None => undated += 1,
        }
    }
    all.extend(changes.iter().filter(|c| within(c.at())).map(change_row));
    let namespaces: BTreeSet<String> = all.iter().filter_map(|r| r.namespace.clone()).collect();
    let kinds: BTreeSet<String> = all.iter().map(|r| r.object_kind.clone()).collect();
    let in_range = all.len();
    all.retain(|r| {
        filter
            .namespace
            .as_ref()
            .is_none_or(|n| r.namespace.as_ref() == Some(n))
            && filter.kind.as_ref().is_none_or(|k| &r.object_kind == k)
            && (!filter.warnings_only || r.warning)
    });
    let rank = |r: &TimelineRow| u8::from(r.kind == TimelineKind::Event);
    all.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then_with(|| rank(a).cmp(&rank(b)))
            .then_with(|| a.id.cmp(&b.id))
    });
    TimelineView {
        rows: all,
        in_range,
        namespaces: namespaces.into_iter().collect(),
        kinds: kinds.into_iter().collect(),
        undated_events: undated,
        store: None,
        saved_since: None,
        store_bytes: 0,
        store_cap_bytes: 0,
    }
}

/// The rows of one object in a view, for its pane.
#[must_use]
pub fn rows_of<'a>(
    view: &'a TimelineView,
    (namespace, kind, name): (Option<&str>, &str, &str),
) -> Vec<&'a TimelineRow> {
    view.rows
        .iter()
        .filter(|r| {
            r.namespace.as_deref() == namespace && r.object_name == name && r.object_kind == kind
        })
        .collect()
}

#[cfg(test)]
mod tests;
