//! The Argo CD attention rule (wave-10.md 10a): an application needs attention when it is not
//! Healthy or not Synced for more than one threshold. Argo CD reports no "since" for sync, so
//! the app measures from the first time it saw the application in that state, and says so.

use super::argo::ArgoAppRow;
use super::reported::Reported;
use crate::operators::{ArgoHealth, ArgoSync};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Why an application needs attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AttentionReason {
    /// Not Healthy (including a health value the app does not know, or none reported).
    NotHealthy,
    /// Not Synced (including a sync value the app does not know, or none reported).
    NotSynced,
    /// Both.
    NotHealthyAndNotSynced,
}

/// Where an application stands against the attention rule. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Attention {
    /// Healthy and Synced.
    Fine,
    /// Not Healthy or not Synced, but not for longer than the threshold yet.
    Watching,
    /// Not Healthy or not Synced for longer than the threshold.
    Needs(AttentionReason),
}

impl Attention {
    /// The state of a row that was just parsed, before any time has passed: `Fine` or `Watching`.
    pub(super) fn first_sight(health: &Reported<ArgoHealth>, sync: &Reported<ArgoSync>) -> Self {
        if Self::reason_of(health, sync).is_some() {
            Self::Watching
        } else {
            Self::Fine
        }
    }

    pub(super) fn reason_of(
        health: &Reported<ArgoHealth>,
        sync: &Reported<ArgoSync>,
    ) -> Option<AttentionReason> {
        let bad_health = health.value() != Some(&ArgoHealth::Healthy);
        let bad_sync = sync.value() != Some(&ArgoSync::Synced);
        match (bad_health, bad_sync) {
            (false, false) => None,
            (true, false) => Some(AttentionReason::NotHealthy),
            (false, true) => Some(AttentionReason::NotSynced),
            (true, true) => Some(AttentionReason::NotHealthyAndNotSynced),
        }
    }
}

/// Remembers when each application was first seen not OK. One per watch; fed each report.
#[derive(Debug, Clone)]
pub struct AttentionTracker {
    threshold: Duration,
    first_bad: BTreeMap<(Option<String>, String), Instant>,
}

impl AttentionTracker {
    /// A tracker that flags an application after `threshold` of being not OK.
    pub fn new(threshold: Duration) -> Self {
        Self {
            threshold,
            first_bad: BTreeMap::new(),
        }
    }

    /// Sets `attention` on every row from what was seen up to `now`. An application that
    /// recovers or disappears is forgotten, so it starts again if it goes bad later.
    pub fn observe(&mut self, now: Instant, rows: &mut [ArgoAppRow]) {
        let mut seen = BTreeMap::new();
        for row in rows.iter_mut() {
            let key = (row.namespace.clone(), row.name.clone());
            let Some(reason) = Attention::reason_of(&row.health, &row.sync) else {
                row.attention = Attention::Fine;
                continue;
            };
            let first = self.first_bad.get(&key).copied().unwrap_or(now);
            seen.insert(key, first);
            row.attention = if now.saturating_duration_since(first) > self.threshold {
                Attention::Needs(reason)
            } else {
                Attention::Watching
            };
        }
        self.first_bad = seen;
    }

    /// How long until the next application turns from watching to needing attention, so the
    /// caller can re-run [`AttentionTracker::observe`] then. `None` when none is waiting.
    pub fn next_due(&self, now: Instant) -> Option<Duration> {
        self.first_bad
            .values()
            .filter_map(|first| {
                let age = now.saturating_duration_since(*first);
                self.threshold
                    .checked_sub(age)
                    .filter(|d| !d.is_zero())
                    .map(|d| d + Duration::from_millis(1))
            })
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::tests::object;
    use super::*;
    use serde_json::json;

    fn row(name: &str, health: &str, sync: &str) -> ArgoAppRow {
        ArgoAppRow::from_object(&object(
            "argocd",
            name,
            "1",
            json!({"status": {"health": {"status": health}, "sync": {"status": sync}}}),
        ))
    }

    // provenance: derived from docs/plans/wave-10.md 10a: "attention list (engine rule: not
    // Healthy or not Synced for more than one watch interval)". The plan names no length, so the
    // threshold is a parameter; "more than" is strict, and time is measured from the first
    // sighting because Argo CD publishes no sync transition time (decision recorded in wave-10.md
    // "As built: 10a").
    #[test]
    fn attention_starts_after_the_threshold_and_is_strict() {
        let base = Instant::now();
        let mut tracker = AttentionTracker::new(Duration::from_secs(30));
        let mut rows = [
            row("a", "Degraded", "Synced"),
            row("b", "Healthy", "Synced"),
        ];
        tracker.observe(base, &mut rows);
        assert_eq!(rows[0].attention, Attention::Watching);
        assert_eq!(rows[1].attention, Attention::Fine);
        tracker.observe(base + Duration::from_secs(30), &mut rows);
        assert_eq!(
            rows[0].attention,
            Attention::Watching,
            "exactly at the threshold is not more than it"
        );
        tracker.observe(base + Duration::from_secs(31), &mut rows);
        assert_eq!(
            rows[0].attention,
            Attention::Needs(AttentionReason::NotHealthy)
        );
    }

    #[test]
    fn unknown_and_absent_values_are_not_ok_and_the_reason_names_both_halves() {
        let base = Instant::now();
        let mut tracker = AttentionTracker::new(Duration::from_secs(1));
        let mut rows = [
            row("x", "Hibernating", "OutOfSync"),
            row("y", "Healthy", "Weird"),
        ];
        tracker.observe(base, &mut rows);
        tracker.observe(base + Duration::from_secs(2), &mut rows);
        assert_eq!(
            rows[0].attention,
            Attention::Needs(AttentionReason::NotHealthyAndNotSynced)
        );
        assert_eq!(
            rows[1].attention,
            Attention::Needs(AttentionReason::NotSynced)
        );
    }

    #[test]
    fn a_recovered_application_starts_over() {
        let base = Instant::now();
        let mut tracker = AttentionTracker::new(Duration::from_secs(10));
        let mut bad = [row("a", "Degraded", "Synced")];
        tracker.observe(base, &mut bad);
        let mut good = [row("a", "Healthy", "Synced")];
        tracker.observe(base + Duration::from_secs(8), &mut good);
        let mut bad_again = [row("a", "Degraded", "Synced")];
        tracker.observe(base + Duration::from_secs(15), &mut bad_again);
        assert_eq!(
            bad_again[0].attention,
            Attention::Watching,
            "the clock restarted at 15s"
        );
        let mut gone: [ArgoAppRow; 0] = [];
        tracker.observe(base + Duration::from_secs(16), &mut gone);
        assert_eq!(tracker.next_due(base + Duration::from_secs(16)), None);
    }

    #[test]
    fn next_due_is_the_earliest_waiting_application() {
        let base = Instant::now();
        let mut tracker = AttentionTracker::new(Duration::from_secs(10));
        let mut rows = [row("a", "Degraded", "Synced")];
        tracker.observe(base, &mut rows);
        let mut rows = [
            row("a", "Degraded", "Synced"),
            row("b", "Degraded", "Synced"),
        ];
        tracker.observe(base + Duration::from_secs(4), &mut rows);
        let due = tracker.next_due(base + Duration::from_secs(5)).unwrap();
        assert!(
            due > Duration::from_secs(5) && due <= Duration::from_millis(5001),
            "{due:?}"
        );
    }
}
