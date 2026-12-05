//! A watch whose rows are parsed from another watch's raw objects (Wave 10): the raw
//! [`Watch`] keeps the one real watch task, and this wrapper turns its latest list into rows
//! once per change. Freshness and scope pass through untouched (rules A1, A2).

use super::Watch;
use kubecortex_core::{QueryResult, Snapshot};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The rows of `f` over a result, with its freshness and scope; other results pass through.
pub(super) fn map_result<T, U>(result: &QueryResult<T>, f: impl FnOnce(&T) -> U) -> QueryResult<U> {
    match result {
        QueryResult::Value(snapshot) => QueryResult::Value(Snapshot {
            value: f(&snapshot.value),
            freshness: snapshot.freshness,
            scope: snapshot.scope.clone(),
        }),
        QueryResult::Unsupported { reason } => QueryResult::Unsupported {
            reason: reason.clone(),
        },
        QueryResult::Error(error) => QueryResult::Error(error.clone()),
    }
}

type Parse<T, U> = Box<dyn Fn(&[T], Instant) -> Vec<U> + Send + Sync>;
type Due = Box<dyn Fn(Instant) -> Option<Duration> + Send + Sync>;

struct Cached<U> {
    /// The raw watch's generation the rows were parsed from.
    source: Option<u64>,
    /// How many times the rows changed; what [`MappedWatch::generation`] reports.
    generation: u64,
    value: Option<Arc<QueryResult<Vec<U>>>>,
    /// When the rows must be parsed again although the raw list did not change.
    recheck_at: Option<Instant>,
}

/// A running watch with parsed rows. Dropping it stops the raw watch.
pub struct MappedWatch<T, U> {
    inner: Watch<T>,
    parse: Parse<T, U>,
    due: Due,
    cache: Mutex<Cached<U>>,
}

impl<T, U> MappedWatch<T, U> {
    pub(super) fn new(inner: Watch<T>, parse: Parse<T, U>, due: Due) -> Self {
        Self {
            inner,
            parse,
            due,
            cache: Mutex::new(Cached {
                source: None,
                generation: 0,
                value: None,
                recheck_at: None,
            }),
        }
    }

    fn refreshed(&self) -> std::sync::MutexGuard<'_, Cached<U>> {
        let now = Instant::now();
        let source = self.inner.generation();
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let due = cache.recheck_at.is_some_and(|at| now >= at);
        if cache.source == Some(source) && !due {
            return cache;
        }
        cache.value = self
            .inner
            .latest()
            .map(|raw| Arc::new(map_result(&raw, |rows| (self.parse)(rows, now))));
        cache.source = Some(source);
        cache.generation = cache.generation.wrapping_add(1);
        cache.recheck_at = (self.due)(now).map(|after| now + after);
        cache
    }

    /// The latest rows, or `None` while the first list has not arrived (connecting).
    pub fn latest(&self) -> Option<Arc<QueryResult<Vec<U>>>> {
        self.refreshed().value.clone()
    }

    /// Goes up by one each time the rows change, so a screen can skip unchanged frames.
    pub fn generation(&self) -> u64 {
        self.refreshed().generation
    }

    /// How long until the rows change with no new data from the cluster (a time-based rule
    /// turning over), so the screen can ask for a repaint then. `None` when nothing is waiting.
    pub fn next_change_in(&self) -> Option<Duration> {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .recheck_at
            .map(|at| at.saturating_duration_since(Instant::now()))
    }
}
