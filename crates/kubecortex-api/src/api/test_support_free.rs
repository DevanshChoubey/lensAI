//! Helpers for `Api` tests that need no fixtures: a fixed clock, ticket waiting. Hermetic: the
//! deadlines only bound the tests (rule E4).

use super::{Api, Ticket, TicketPoll};
use crate::backend::ClusterBackend;
use kubecortex_core::Clock;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A clock that always reads the same instant, far from zero so ages subtract.
pub(super) struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_hours(500_000)
    }
}

pub(super) fn api_over(backend: Arc<dyn ClusterBackend>) -> Api {
    Api::new(backend, Arc::new(FixedClock), Arc::new(|| {})).unwrap()
}

/// Waits for a ticket's answer. The deadline only bounds the test.
pub(super) fn wait_ticket<T>(mut ticket: Ticket<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match ticket.poll() {
            TicketPoll::Ready(value) => return value,
            TicketPoll::Pending => {}
            TicketPoll::Lost => panic!("ticket lost"),
        }
        assert!(Instant::now() < deadline, "ticket not answered in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Polls `cond` until it holds, failing after two seconds.
pub(super) fn wait_until(mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !cond() {
        assert!(Instant::now() < deadline, "condition not met in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}
