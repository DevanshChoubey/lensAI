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
