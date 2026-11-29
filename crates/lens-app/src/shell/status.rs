//! What the rail's health ring shows for a context, worked out in one place from a query result.
//!
//! The ring only shows what the app last saw (mock: `design/mock/NOTES.md`, "The cluster rail is
//! labelled"). The UI never derives it from cluster state itself (rule C5): the app passes the
//! result of the context's watch through [`rail_status`] and hands the answer to the rail.

use super::time::{ClockZone, format_hms};
use lens_core::{Freshness, QueryErrorKind, QueryResult};
use std::time::SystemTime;

/// The colour of a context's health ring (`.ring-av.ok|bad|warn|none` in the mock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailHealth {
    /// Green: a live watch, or healthy when last seen.
    Ok,
    /// Red: failing or disconnected.
    Bad,
    /// Amber: stale, a snapshot, or signed out.
    Warn,
    /// Grey, no fill: the app has not opened this context (or has not heard back yet).
    NotOpened,
}

/// A ring colour with the words for the tooltip and accessible name (`kind-dev: not opened`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailStatus {
    /// The ring colour.
    pub health: RailHealth,
    /// What the ring says, in words ("live", "stale", "signed out").
    pub note: String,
}

impl RailStatus {
    /// The status of a context nothing has been heard from.
    pub fn not_opened() -> Self {
        Self {
            health: RailHealth::NotOpened,
            note: "not opened".to_owned(),
        }
    }
}

impl RailStatus {
    /// The status of a context the user has switched away from: its watch is dropped, so the ring
    /// keeps its colour but the words say it is what was seen at `time` (the mock's "healthy at
    /// 14:05:40"), never "live".
    #[must_use]
    pub fn left_at(&self, time: SystemTime, zone: ClockZone) -> Self {
        Self {
            health: self.health,
            note: format!("last seen {} at {}", self.note, format_hms(time, zone)),
        }
    }
}

/// Maps the latest result of a context's watch to its ring (rule A2: only a live watch is green).
///
/// - no result yet (not opened, or connecting): [`RailHealth::NotOpened`]
/// - live: `Ok`; stale or snapshot: `Warn`
/// - `AuthExpired`: `Warn`, "signed out"; every other error kind: `Bad`
/// - `Unsupported`: `Warn`, because the app cannot tell, and green or red would claim to.
pub fn rail_status<T>(result: Option<&QueryResult<T>>) -> RailStatus {
    let (health, note) = match result {
        None => return RailStatus::not_opened(),
        Some(QueryResult::Value(snapshot)) => match snapshot.freshness {
            Freshness::Live => (RailHealth::Ok, "live".to_owned()),
            Freshness::Stale { .. } => (RailHealth::Warn, "stale".to_owned()),
            Freshness::Snapshot { .. } => (RailHealth::Warn, "snapshot".to_owned()),
        },
        Some(QueryResult::Unsupported { .. }) => (RailHealth::Warn, "not supported".to_owned()),
        Some(QueryResult::Error(error)) => match error.kind {
            QueryErrorKind::AuthExpired => (RailHealth::Warn, "signed out".to_owned()),
            QueryErrorKind::Unsupported => (RailHealth::Warn, "not supported".to_owned()),
            QueryErrorKind::Forbidden
            | QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Conflict
            | QueryErrorKind::Refused
            | QueryErrorKind::Other => (RailHealth::Bad, error.kind.to_string()),
        },
    };
    RailStatus { health, note }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lens_core::{ContextId, QueryError, ResultScope, Snapshot, Target};
    use std::time::{Duration, UNIX_EPOCH};

    fn value(freshness: Freshness) -> QueryResult<Vec<u8>> {
        QueryResult::Value(Snapshot {
            value: Vec::new(),
            freshness,
            scope: ResultScope::Complete,
        })
    }

    fn error(kind: QueryErrorKind) -> QueryResult<Vec<u8>> {
        QueryResult::Error(QueryError {
            kind,
            target: Target {
                context: ContextId("edge-lab".to_owned()),
                namespace: None,
                kind: "Namespace".to_owned(),
                name: None,
            },
            message: "example".to_owned(),
        })
    }

    // provenance: derived from design/mock/index.html (contract, F5: "green live or healthy, red
    // failing or disconnected, amber stale or signed out, grey when not opened") and rule A2.
    #[test]
    fn live_is_green_and_stale_or_snapshot_is_amber() {
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        assert_eq!(
            rail_status(Some(&value(Freshness::Live))).health,
            RailHealth::Ok
        );
        assert_eq!(
            rail_status(Some(&value(Freshness::Stale { since: t }))).health,
            RailHealth::Warn
        );
        assert_eq!(
            rail_status(Some(&value(Freshness::Snapshot { at: t }))).health,
            RailHealth::Warn
        );
    }

    #[test]
    fn signed_out_is_amber_and_other_errors_are_red() {
        let signed_out = rail_status(Some(&error(QueryErrorKind::AuthExpired)));
        assert_eq!(signed_out.health, RailHealth::Warn);
        assert_eq!(signed_out.note, "signed out");
        for kind in [
            QueryErrorKind::Forbidden,
            QueryErrorKind::NotServed,
            QueryErrorKind::ConnectionFailed,
            QueryErrorKind::BadKubeconfig,
            QueryErrorKind::Other,
        ] {
            assert_eq!(rail_status(Some(&error(kind))).health, RailHealth::Bad);
        }
    }

    #[test]
    fn no_result_is_not_opened_and_unsupported_is_never_green_or_red() {
        let none: Option<&QueryResult<Vec<u8>>> = None;
        assert_eq!(rail_status(none), RailStatus::not_opened());
        let unsupported = QueryResult::<Vec<u8>>::Unsupported {
            reason: "no".to_owned(),
        };
        assert_eq!(rail_status(Some(&unsupported)).health, RailHealth::Warn);
    }
}
