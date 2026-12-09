//! The hourly limit and the queue (design, "Manual triage and limits"). Pure: time is passed in
//! (rule C6), nothing is run here.
//!
//! The window slides: a run may start when fewer than the limit started in the last hour. An
//! issue over the limit waits in the [`Queue`], newest first, for the next slot.

use kubecortex_core::sre::IssueId;
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

/// The length of the window.
pub const WINDOW: Duration = Duration::from_hours(1);

/// The answer to "may a triage run start now?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Yes, and it is counted.
    Granted,
    /// No: the limit is reached. The window has room again at `next_at`.
    Full {
        /// When the oldest counted run leaves the window.
        next_at: SystemTime,
    },
}

/// The start times of the runs counted against the limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limiter {
    starts: VecDeque<SystemTime>,
}

impl Limiter {
    fn in_window(start: SystemTime, now: SystemTime) -> bool {
        // A start in the future (the clock moved back) still counts: never allow more than asked.
        now.duration_since(start).map_or(true, |age| age < WINDOW)
    }

    fn trim(&mut self, now: SystemTime) {
        self.starts.retain(|s| Self::in_window(*s, now));
    }

    /// Counts a run starting at `now` when the window has room.
    pub fn try_start(&mut self, now: SystemTime, per_hour: u32) -> Slot {
        self.trim(now);
        let used = u32::try_from(self.starts.len()).unwrap_or(u32::MAX);
        if used < per_hour {
            self.starts.push_back(now);
            return Slot::Granted;
        }
        let oldest = self.starts.iter().min().copied().unwrap_or(now);
        Slot::Full {
            next_at: oldest + WINDOW,
        }
    }

    /// How many runs started in the last hour.
    pub fn used(&self, now: SystemTime) -> u32 {
        let n = self
            .starts
            .iter()
            .filter(|s| Self::in_window(**s, now))
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// Whether a run would be refused now (without counting one).
    pub fn is_full(&self, now: SystemTime, per_hour: u32) -> bool {
        self.used(now) >= per_hour
    }
}

/// Issues waiting for a slot. Each issue once; queued again, it moves to the front.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    items: Vec<(IssueId, SystemTime)>,
}

impl Queue {
    /// Adds `id`, queued at `at` (replacing an earlier entry for it).
    pub fn push(&mut self, id: IssueId, at: SystemTime) {
        self.items.retain(|(i, _)| *i != id);
        self.items.push((id, at));
    }

    /// Takes the issue queued most recently (ties by id, the smaller first).
    pub fn pop_newest(&mut self) -> Option<(IssueId, SystemTime)> {
        let best = self
            .items
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(i, _)| i)?;
        Some(self.items.remove(best))
    }

    /// Drops `id`; whether it was queued.
    pub fn remove(&mut self, id: &IssueId) -> bool {
        let before = self.items.len();
        self.items.retain(|(i, _)| i != id);
        self.items.len() != before
    }

    /// Whether `id` is queued.
    pub fn contains(&self, id: &IssueId) -> bool {
        self.items.iter().any(|(i, _)| i == id)
    }

    /// How many are waiting.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether none is waiting.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The waiting ids, newest first.
    pub fn ids(&self) -> Vec<IssueId> {
        let mut v: Vec<&(IssueId, SystemTime)> = self.items.iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.into_iter().map(|(i, _)| i.clone()).collect()
    }
}
