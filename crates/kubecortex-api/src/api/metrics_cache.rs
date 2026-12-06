//! Wave 17: the history cache. One answer per (context, source, query, target, range, step),
//! kept for one step (a newer sample cannot exist sooner), asked at most once at a time
//! (single-flight), with at most [`MAX_IN_FLIGHT`] queries in flight per source. Only answers
//! are kept: an error or `Unsupported` is asked again next time. Time comes from the injected
//! [`Clock`] (rule E4).

use crate::metrics::RangeReply;
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use kubecortex_core::{Clock, QueryResult};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tokio::sync::Semaphore;

/// The most queries in flight to one source at once.
pub const MAX_IN_FLIGHT: usize = 4;

type Flight = Shared<BoxFuture<'static, QueryResult<RangeReply>>>;

/// One kept answer and when it was read.
#[derive(Debug, Clone)]
struct Kept {
    read_at: SystemTime,
    step: Duration,
    result: QueryResult<RangeReply>,
}

#[derive(Default)]
struct Inner {
    kept: BTreeMap<String, Kept>,
    flying: BTreeMap<String, Flight>,
    gates: BTreeMap<String, Arc<Semaphore>>,
}

/// One cached ask: the answer, when it was read, and whether it came from the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The answer.
    pub result: QueryResult<RangeReply>,
    /// When the source was read (for a cached answer, the first read).
    pub read_at: SystemTime,
    /// Whether this answer came from the cache.
    pub cached: bool,
}

/// What a cache entry is keyed by, and the source it is gated by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CacheKey {
    /// The context and source, as one string: the gate of [`MAX_IN_FLIGHT`].
    pub(super) source: String,
    /// The rest of the key: query, target, range and step.
    pub(super) ask: String,
}

impl CacheKey {
    fn full(&self) -> String {
        format!("{}\u{1f}{}", self.source, self.ask)
    }
}

/// Removes a flight from the registry when the task waiting on it unwinds from a panic.
struct DeadFlight<'a> {
    cache: &'a RangeCache,
    key: String,
}

impl Drop for DeadFlight<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.cache.lock().flying.remove(&self.key);
        }
    }
}

/// The history cache, shared by every metrics screen of one `Api`.
#[derive(Default)]
pub(crate) struct RangeCache {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for RangeCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RangeCache").finish_non_exhaustive()
    }
}

impl RangeCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets every kept answer whose source starts with `prefix` ("Read again").
    pub(super) fn forget(&self, prefix: &str) {
        self.lock().kept.retain(|key, _| !key.starts_with(prefix));
    }

    /// The answer for `key`: kept when younger than `step`, joined when already being asked,
    /// otherwise asked through `fetch` once a slot of the source is free.
    pub(super) async fn get<F>(
        self: &Arc<Self>,
        clock: &dyn Clock,
        key: &CacheKey,
        step: Duration,
        fetch: F,
    ) -> Fetched
    where
        F: FnOnce() -> BoxFuture<'static, QueryResult<RangeReply>>,
    {
        let full = key.full();
        let flight = {
            let mut inner = self.lock();
            let now = clock.now();
            if let Some(kept) = inner.kept.get(&full)
                && now
                    .duration_since(kept.read_at)
                    .is_ok_and(|age| age < kept.step)
            {
                return Fetched {
                    result: kept.result.clone(),
                    read_at: kept.read_at,
                    cached: true,
                };
            }
            if let Some(flight) = inner.flying.get(&full) {
                flight.clone()
            } else {
                let gate = Arc::clone(
                    inner
                        .gates
                        .entry(key.source.clone())
                        .or_insert_with(|| Arc::new(Semaphore::new(MAX_IN_FLIGHT))),
                );
                let asked = fetch();
                let flight = async move {
                    // The semaphore is never closed; if it were, the ask still runs.
                    let _permit = gate.acquire_owned().await.ok();
                    asked.await
                }
                .boxed()
                .shared();
                inner.flying.insert(full.clone(), flight.clone());
                flight
            }
        };
        // If the task dies while waiting (the flight panicked), the dead flight must not stay
        // registered for the next ask of this key to join.
        let _guard = DeadFlight {
            cache: self.as_ref(),
            key: full.clone(),
        };
        let result = flight.await;
        let read_at = clock.now();
        let mut inner = self.lock();
        inner.flying.remove(&full);
        if matches!(result, QueryResult::Value(_)) {
            let fresher = inner.kept.get(&full).is_none_or(|k| k.read_at <= read_at);
            if fresher {
                inner.kept.insert(
                    full,
                    Kept {
                        read_at,
                        step,
                        result: result.clone(),
                    },
                );
            }
        }
        Fetched {
            result,
            read_at,
            cached: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::MetricAnswer;
    use kubecortex_core::{Freshness, ResultScope, Snapshot};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::UNIX_EPOCH;

    struct Manual(Mutex<SystemTime>);

    impl Clock for Manual {
        fn now(&self) -> SystemTime {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Manual {
        fn advance(&self, by: Duration) {
            let mut now = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            *now += by;
        }
    }

    fn reply() -> QueryResult<RangeReply> {
        QueryResult::Value(Snapshot {
            value: RangeReply {
                start_seconds: 0,
                end_seconds: 90,
                step_seconds: 90,
                answer: MetricAnswer {
                    series: Vec::new(),
                    gaps: Vec::new(),
                },
                dropped: Vec::new(),
                forwarded: None,
            },
            freshness: Freshness::Snapshot { at: UNIX_EPOCH },
            scope: ResultScope::Complete,
        })
    }

    fn key(source: &str, ask: &str) -> CacheKey {
        CacheKey {
            source: source.to_owned(),
            ask: ask.to_owned(),
        }
    }

    fn counted(
        calls: &Arc<AtomicUsize>,
    ) -> impl FnOnce() -> BoxFuture<'static, QueryResult<RangeReply>> {
        let calls = Arc::clone(calls);
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { reply() }.boxed()
        }
    }

    #[tokio::test]
    async fn an_answer_is_kept_for_one_step_then_asked_again() {
        // Step 90 s (the 6 h range). Read at t0; at t0 + 40 s it is cached and says it was
        // read at t0 (the mock's "read 40 s ago"); at t0 + 90 s the step has passed, so it is
        // asked again.
        let clock = Manual(Mutex::new(UNIX_EPOCH + Duration::from_secs(1_000)));
        let cache = Arc::new(RangeCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let step = Duration::from_secs(90);
        let k = key("staging-eu/prom", "cpu");
        let first = cache.get(&clock, &k, step, counted(&calls)).await;
        assert!(!first.cached);
        clock.advance(Duration::from_secs(40));
        let second = cache.get(&clock, &k, step, counted(&calls)).await;
        assert!(second.cached);
        assert_eq!(second.read_at, UNIX_EPOCH + Duration::from_secs(1_000));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        clock.advance(Duration::from_secs(50));
        let third = cache.get(&clock, &k, step, counted(&calls)).await;
        assert!(!third.cached);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn errors_are_not_kept_and_forget_drops_a_source() {
        let clock = Manual(Mutex::new(UNIX_EPOCH));
        let cache = Arc::new(RangeCache::default());
        let step = Duration::from_secs(15);
        let k = key("staging-eu/prom", "cpu");
        let unsupported = || {
            async {
                QueryResult::Unsupported {
                    reason: "no".to_owned(),
                }
            }
            .boxed()
        };
        let _ = cache.get(&clock, &k, step, unsupported).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let _ = cache.get(&clock, &k, step, counted(&calls)).await;
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the Unsupported was not kept"
        );
        cache.forget("staging-eu/");
        let again = cache.get(&clock, &k, step, counted(&calls)).await;
        assert!(!again.cached);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn an_ask_that_panics_does_not_poison_the_next_one() {
        // The task that asked dies mid-flight. The next ask for the same key must run its own
        // fetch, not join the dead flight and die with it.
        let clock = Arc::new(Manual(Mutex::new(UNIX_EPOCH)));
        let cache = Arc::new(RangeCache::default());
        let step = Duration::from_secs(15);
        let k = key("staging-eu/prom", "cpu");
        let dying = {
            let (cache, clock, k) = (Arc::clone(&cache), Arc::clone(&clock), k.clone());
            tokio::spawn(async move {
                cache
                    .get(clock.as_ref(), &k, step, || {
                        async { panic!("the task dies") }.boxed()
                    })
                    .await
            })
        };
        assert!(dying.await.is_err(), "the first ask died");
        let calls = Arc::new(AtomicUsize::new(0));
        let again = tokio::spawn({
            let (cache, clock, calls) =
                (Arc::clone(&cache), Arc::clone(&clock), Arc::clone(&calls));
            async move { cache.get(clock.as_ref(), &k, step, counted(&calls)).await }
        });
        let fetched = again.await;
        assert!(fetched.is_ok(), "the next ask did not die with the first");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "it asked afresh");
    }

    #[tokio::test]
    async fn the_same_ask_in_flight_is_asked_once() {
        let clock = Arc::new(Manual(Mutex::new(UNIX_EPOCH)));
        let cache = Arc::new(RangeCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let (open, gate) = tokio::sync::oneshot::channel::<()>();
        let gate = gate.shared();
        let k = key("staging-eu/prom", "cpu");
        let step = Duration::from_secs(15);
        let held = |gate: futures::future::Shared<tokio::sync::oneshot::Receiver<()>>,
                    calls: Arc<AtomicUsize>| {
            move || {
                calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    let _ = gate.await;
                    reply()
                }
                .boxed()
            }
        };
        let a = cache.get(
            clock.as_ref(),
            &k,
            step,
            held(gate.clone(), Arc::clone(&calls)),
        );
        let b = cache.get(
            clock.as_ref(),
            &k,
            step,
            held(gate.clone(), Arc::clone(&calls)),
        );
        let both = futures::future::join(a, b);
        let _ = open.send(());
        let (a, b) = both.await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(a.result, b.result);
    }

    #[tokio::test]
    async fn at_most_four_asks_run_at_once_per_source() {
        let clock = Arc::new(Manual(Mutex::new(UNIX_EPOCH)));
        let cache = Arc::new(RangeCache::default());
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let step = Duration::from_secs(15);
        let mut asks = Vec::new();
        for i in 0..7 {
            let running = Arc::clone(&running);
            let peak = Arc::clone(&peak);
            let k = key("staging-eu/prom", &format!("q{i}"));
            let cache = Arc::clone(&cache);
            let clock = Arc::clone(&clock);
            asks.push(tokio::spawn(async move {
                cache
                    .get(clock.as_ref(), &k, step, move || {
                        async move {
                            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(now, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(20)).await;
                            running.fetch_sub(1, Ordering::SeqCst);
                            reply()
                        }
                        .boxed()
                    })
                    .await
            }));
        }
        for ask in asks {
            let _ = ask.await;
        }
        assert_eq!(peak.load(Ordering::SeqCst), MAX_IN_FLIGHT);
    }
}
