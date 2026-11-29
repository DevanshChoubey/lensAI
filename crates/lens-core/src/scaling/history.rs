//! Replica history: what this app saw of a workload's replicas while it was open (Wave 11).
//! Gaps are stated as unknown, never interpolated and never drawn flat. It is not a metrics
//! history: no Prometheus is read in this wave.

use super::common::WorkloadRef;
use crate::ContextId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

/// The label every history view carries.
pub const HISTORY_LABEL: &str = "Observed by this app while it was open, kept in memory for this session. Not a metrics history; periods marked unknown were not observed.";

/// Why a stretch of time was not observed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GapReason {
    /// The watch or read feeding the history dropped.
    WatchDropped,
    /// A read failed.
    ReadFailed {
        /// The failure, as reported.
        reason: String,
    },
    /// The context was not open.
    ContextClosed,
    /// No sample arrived for longer than the allowed silence, for a reason this app did not see.
    NoSample,
}

/// One entry of a history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryEntry {
    /// A reading.
    Sample {
        /// When it was read.
        at: SystemTime,
        /// The HPA's desired count, when one was reported.
        desired: Option<u32>,
        /// Ready replicas.
        ready: u32,
    },
    /// Unknown time.
    Gap {
        /// Last time before the gap that was observed.
        from: SystemTime,
        /// When observing resumed; `None` while the gap is still open.
        to: Option<SystemTime>,
        /// Why.
        reason: GapReason,
    },
}

/// The history of one workload, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaHistory {
    /// What the history is (always [`HISTORY_LABEL`]).
    pub label: String,
    /// Entries in time order.
    pub entries: Vec<HistoryEntry>,
    /// How many older entries were dropped to stay within the capacity.
    pub dropped: u64,
}

#[derive(Debug, Clone, Default)]
struct Series {
    entries: Vec<HistoryEntry>,
    dropped: u64,
}

/// The recorder: one series per context and workload, in memory, bounded.
#[derive(Debug, Clone)]
pub struct ReplicaRecorder {
    series: BTreeMap<(ContextId, WorkloadRef), Series>,
    capacity: usize,
    max_silence: Duration,
}

impl ReplicaRecorder {
    /// A recorder keeping at most `capacity` entries per workload and treating more than
    /// `max_silence` between two samples as a gap.
    pub fn new(capacity: usize, max_silence: Duration) -> Self {
        Self {
            series: BTreeMap::new(),
            capacity: capacity.max(2),
            max_silence,
        }
    }

    fn last_sample(series: &Series) -> Option<SystemTime> {
        series.entries.iter().rev().find_map(|e| match e {
            HistoryEntry::Sample { at, .. } => Some(*at),
            HistoryEntry::Gap { .. } => None,
        })
    }

    /// Records a reading. An open gap is closed at `at`; when no gap is open and the last
    /// sample is older than the allowed silence, a `NoSample` gap is recorded first.
    pub fn observe(
        &mut self,
        context: &ContextId,
        workload: &WorkloadRef,
        at: SystemTime,
        desired: Option<u32>,
        ready: u32,
    ) {
        let max_silence = self.max_silence;
        let s = self
            .series
            .entry((context.clone(), workload.clone()))
            .or_default();
        match s.entries.last_mut() {
            Some(HistoryEntry::Gap { to, .. }) if to.is_none() => *to = Some(at),
            Some(HistoryEntry::Gap { .. } | HistoryEntry::Sample { .. }) | None => {
                if let Some(last) = Self::last_sample(s)
                    && at.duration_since(last).is_ok_and(|d| d > max_silence)
                    && matches!(s.entries.last(), Some(HistoryEntry::Sample { .. }))
                {
                    s.entries.push(HistoryEntry::Gap {
                        from: last,
                        to: Some(at),
                        reason: GapReason::NoSample,
                    });
                }
            }
        }
        s.entries.push(HistoryEntry::Sample { at, desired, ready });
        self.trim(context, workload);
    }

    /// Marks every series of `context` as unobserved from `at` (the last sample is the start of
    /// the gap) until the next reading.
    pub fn mark_unobserved(&mut self, context: &ContextId, at: SystemTime, reason: &GapReason) {
        for ((c, _), s) in &mut self.series {
            if c != context {
                continue;
            }
            let open = matches!(s.entries.last(), Some(HistoryEntry::Gap { to: None, .. }));
            if open {
                continue;
            }
            let from = Self::last_sample(s).unwrap_or(at);
            s.entries.push(HistoryEntry::Gap {
                from,
                to: None,
                reason: reason.clone(),
            });
        }
    }

    fn trim(&mut self, context: &ContextId, workload: &WorkloadRef) {
        if let Some(s) = self.series.get_mut(&(context.clone(), workload.clone())) {
            while s.entries.len() > self.capacity {
                s.entries.remove(0);
                s.dropped += 1;
            }
        }
    }

    /// The history of one workload, empty when nothing was observed.
    pub fn history(&self, context: &ContextId, workload: &WorkloadRef) -> ReplicaHistory {
        let s = self.series.get(&(context.clone(), workload.clone()));
        ReplicaHistory {
            label: HISTORY_LABEL.to_owned(),
            entries: s.map_or_default(|s| s.entries.clone()),
            dropped: s.map_or(0, |s| s.dropped),
        }
    }
}
