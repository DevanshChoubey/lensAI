//! The MCP server's budgets (rule D5: nothing from outside allocates without bound): a call rate
//! per client over the injected clock (rule C6), the activity log's length, a message's length,
//! the connections, and how much one call may return.

use lensai_core::McpActivity;
use std::collections::VecDeque;
use std::time::Duration;
#[cfg(any(unix, test))]
use std::time::SystemTime;

/// Tool calls one client may make in one [`RATE_WINDOW`].
#[cfg(any(unix, test))]
pub(crate) const RATE_CALLS: usize = 120;
/// The window [`RATE_CALLS`] counts over.
#[cfg(any(unix, test))]
pub(crate) const RATE_WINDOW: Duration = Duration::from_secs(60);
/// Lines of activity kept; the oldest go first.
#[cfg(any(unix, test))]
pub(crate) const ACTIVITY_CAP: usize = 500;
/// The longest message line accepted, in bytes. An Edit YAML proposal carries a whole object.
#[cfg(any(unix, test))]
pub(crate) const MAX_LINE: usize = 1024 * 1024;
/// The most connections open at once, over every client.
#[cfg(unix)]
pub(crate) const MAX_CONNECTIONS: usize = 16;
/// The most bytes of text one call returns; longer results are cut by entries and say so.
#[cfg(any(unix, test))]
pub(crate) const RESULT_BYTES_CAP: usize = 64 * 1024;
/// How long a proposal waits for the user before it expires.
pub(crate) const PROPOSAL_TTL: Duration = Duration::from_mins(15);
/// How long the first line (the bridge's hello) may take.
#[cfg(any(unix, test))]
pub(crate) const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// A sliding-window call counter for one client.
#[derive(Debug, Default)]
#[cfg(any(unix, test))]
pub(crate) struct RateLimiter {
    calls: VecDeque<SystemTime>,
}

#[cfg(any(unix, test))]
impl RateLimiter {
    /// Counts a call at `now` and says whether it is within budget. A call over budget is not
    /// counted, so a client that keeps calling is not locked out past the window.
    pub(crate) fn admit(&mut self, now: SystemTime) -> bool {
        while let Some(first) = self.calls.front() {
            let age = now.duration_since(*first).unwrap_or(Duration::ZERO);
            if age >= RATE_WINDOW {
                self.calls.pop_front();
            } else {
                break;
            }
        }
        if self.calls.len() >= RATE_CALLS {
            return false;
        }
        self.calls.push_back(now);
        true
    }
}

/// The activity log, newest first, at most [`ACTIVITY_CAP`] lines.
#[derive(Debug, Default)]
pub(crate) struct ActivityLog {
    lines: VecDeque<McpActivity>,
}

impl ActivityLog {
    #[cfg(any(unix, test))]
    pub(crate) fn push(&mut self, line: McpActivity) {
        self.lines.push_front(line);
        self.lines.truncate(ACTIVITY_CAP);
    }

    pub(crate) fn list(&self) -> Vec<McpActivity> {
        self.lines.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensai_core::{McpCallResult, McpClientId};
    use std::time::UNIX_EPOCH;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
    }

    #[test]
    fn the_budget_is_per_window_and_refills() {
        // derived: RATE_CALLS calls in any RATE_WINDOW; the 121st inside the window is refused,
        // and once the first call is a full window old there is room again.
        let mut limiter = RateLimiter::default();
        for _ in 0..RATE_CALLS {
            assert!(limiter.admit(at(0)));
        }
        assert!(!limiter.admit(at(59)));
        assert!(limiter.admit(at(60)));
    }

    #[test]
    fn the_activity_log_keeps_the_newest_lines_only() {
        // derived: ACTIVITY_CAP lines, newest first.
        let mut log = ActivityLog::default();
        for i in 0..(ACTIVITY_CAP + 3) {
            log.push(McpActivity {
                at: at(u64::try_from(i).unwrap()),
                client: McpClientId(1),
                client_name: "editor".to_owned(),
                tool: "read_pods".to_owned(),
                target: "staging-eu".to_owned(),
                result: McpCallResult::Answered,
            });
        }
        let lines = log.list();
        assert_eq!(lines.len(), ACTIVITY_CAP);
        assert_eq!(lines[0].at, at(u64::try_from(ACTIVITY_CAP + 2).unwrap()));
    }
}
