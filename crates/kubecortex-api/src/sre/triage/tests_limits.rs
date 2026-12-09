//! Expected values are `derived` from the design's "Manual triage and limits" and section 3 (at
//! most N runs per hour, over the limit queued newest first), with the window arithmetic written
//! in each test.

use super::limits::{Limiter, Queue, Slot, WINDOW};
use kubecortex_core::sre::IssueId;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
}

fn id(n: &str) -> IssueId {
    IssueId(n.to_owned())
}

/// Limit 3 per hour. Starts at 0, 10, 20 s fill it; the 4th at 30 s is refused and the window has
/// room at 0 s + 3600 s. At 3600 s the first has aged out (age 3600 s is not inside the window),
/// so a run is granted; at 3601 s only the 10 s and 20 s and the 3600 s start count.
#[test]
fn the_hourly_window_slides() {
    let mut l = Limiter::default();
    assert_eq!(l.try_start(t(0), 3), Slot::Granted);
    assert_eq!(l.try_start(t(10), 3), Slot::Granted);
    assert_eq!(l.try_start(t(20), 3), Slot::Granted);
    assert_eq!(
        l.try_start(t(30), 3),
        Slot::Full {
            next_at: t(0) + WINDOW
        }
    );
    assert_eq!(l.used(t(30)), 3);
    assert_eq!(
        l.try_start(t(3599), 3),
        Slot::Full {
            next_at: t(0) + WINDOW
        }
    );
    assert_eq!(l.try_start(t(3600), 3), Slot::Granted);
    assert_eq!(l.used(t(3601)), 3);
    assert_eq!(
        l.try_start(t(3601), 3),
        Slot::Full {
            next_at: t(10) + WINDOW
        }
    );
}

#[test]
fn a_refused_run_is_not_counted() {
    let mut l = Limiter::default();
    assert_eq!(l.try_start(t(0), 1), Slot::Granted);
    for s in 1..5 {
        assert!(matches!(l.try_start(t(s), 1), Slot::Full { .. }));
    }
    assert_eq!(l.used(t(5)), 1);
    assert!(l.is_full(t(5), 1));
    assert!(!l.is_full(t(5), 2));
}

#[test]
fn a_limit_of_zero_allows_nothing() {
    let mut l = Limiter::default();
    assert!(matches!(l.try_start(t(0), 0), Slot::Full { .. }));
}

#[test]
fn the_queue_runs_the_most_recently_queued_first_each_issue_once() {
    let mut q = Queue::default();
    q.push(id("a"), t(1));
    q.push(id("b"), t(3));
    q.push(id("c"), t(2));
    assert_eq!(q.ids(), [id("b"), id("c"), id("a")]);
    q.push(id("a"), t(9));
    assert_eq!(q.len(), 3);
    assert_eq!(q.pop_newest(), Some((id("a"), t(9))));
    assert_eq!(q.pop_newest(), Some((id("b"), t(3))));
    assert!(q.remove(&id("c")));
    assert!(!q.remove(&id("c")));
    assert!(q.is_empty());
    assert_eq!(q.pop_newest(), None);
}

#[test]
fn equal_times_break_by_id() {
    let mut q = Queue::default();
    q.push(id("b"), t(5));
    q.push(id("a"), t(5));
    assert_eq!(q.pop_newest(), Some((id("a"), t(5))));
}
