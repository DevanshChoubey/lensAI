//! The App log (Wave 36, rule F7; the mock's `SCREENS.applog`): the lines KubeCortex AI's own
//! code logged this run, newest first, kept in memory only (never written to disk, never sent).
//!
//! Every line is masked with the pod-log rules (`reads::mask`, rule D7) before it is kept: that is
//! a heuristic over a named list, not a guarantee, so the screen says so and does not claim more.
//! The buffer holds the last [`CAPACITY`] lines. The app feeds it from a `tracing` layer; nothing
//! here invents a line, so a quiet run shows an empty log.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

/// How many lines are kept.
pub const CAPACITY: usize = 500;

/// The longest message kept, in characters; a longer one ends with an ellipsis.
const LONGEST: usize = 600;

/// How serious a line is. Closed: a match over it names every level (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Something failed.
    Error,
    /// Something is off but the app went on.
    Warn,
    /// Something happened.
    Info,
}

impl LogLevel {
    /// The word the screen shows.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
        }
    }
}

/// One kept line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// When it was logged.
    pub at: SystemTime,
    /// How serious.
    pub level: LogLevel,
    /// The module that logged it (`kubecortex_api::api`, ...).
    pub source: String,
    /// What it said, masked.
    pub message: String,
}

/// The in-memory log.
#[derive(Debug, Default)]
pub struct AppLog {
    lines: Mutex<VecDeque<LogLine>>,
}

impl AppLog {
    /// An empty log.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps one line, masked and cut to a sane length, dropping the oldest past [`CAPACITY`].
    pub fn record(&self, at: SystemTime, level: LogLevel, source: &str, message: &str) {
        let mut message = crate::reads::mask_text(message);
        if message.chars().count() > LONGEST {
            message = message.chars().take(LONGEST).collect::<String>() + "\u{2026}";
        }
        let line = LogLine {
            at,
            level,
            source: source.to_owned(),
            message,
        };
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() >= CAPACITY {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    /// The kept lines, newest first.
    #[must_use]
    pub fn newest_first(&self) -> Vec<LogLine> {
        let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.iter().rev().cloned().collect()
    }
}

/// The log of this process, which the app's `tracing` layer feeds and `Api::new` reads.
#[must_use]
pub fn global() -> Arc<AppLog> {
    static LOG: OnceLock<Arc<AppLog>> = OnceLock::new();
    Arc::clone(LOG.get_or_init(|| Arc::new(AppLog::new())))
}

#[cfg(test)]
mod tests;
