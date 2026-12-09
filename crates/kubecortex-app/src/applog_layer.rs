//! Feeds the App log (Wave 36, rule F7) from the app's own `tracing` events.
//!
//! One layer on the process-wide subscriber: every event at INFO or above becomes a line of
//! [`kubecortex_api::applog::AppLog`], which masks it before keeping it. Debug and trace events
//! are not kept. The layer reads the event's fields as text and does nothing else with them.

use kubecortex_api::applog::{AppLog, LogLevel};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::SystemTime;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

/// The layer; give it the log the App log screen reads.
pub struct AppLogLayer {
    log: Arc<AppLog>,
}

impl AppLogLayer {
    /// A layer that keeps INFO, WARN and ERROR events in `log`.
    #[must_use]
    pub fn new(log: Arc<AppLog>) -> Self {
        Self { log }
    }
}

/// An event's message, then its other fields as `name=value`.
#[derive(Default)]
struct Text {
    message: String,
    fields: String,
}

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for AppLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let level = *event.metadata().level();
        let kept = if level == Level::ERROR {
            LogLevel::Error
        } else if level == Level::WARN {
            LogLevel::Warn
        } else if level == Level::INFO {
            LogLevel::Info
        } else {
            return;
        };
        let mut text = Text::default();
        event.record(&mut text);
        let line = format!("{}{}", text.message, text.fields);
        self.log.record(
            SystemTime::now(),
            kept,
            event.metadata().target(),
            line.trim(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::prelude::*;

    // provenance: derived. The layer's contract (rule F7, the mock's App log): INFO, WARN and
    // ERROR events become lines with their level, target and message; DEBUG and TRACE do not;
    // a credential in a field is masked by the log (rule D7).
    fn run(emit: impl FnOnce()) -> Arc<AppLog> {
        let log = Arc::new(AppLog::new());
        let subscriber = tracing_subscriber::registry().with(AppLogLayer::new(Arc::clone(&log)));
        tracing::subscriber::with_default(subscriber, emit);
        log
    }

    #[test]
    #[expect(
        clippy::cognitive_complexity,
        reason = "the tracing macros expand to branches"
    )]
    fn info_warn_and_error_become_lines_with_their_fields_and_debug_does_not() {
        let log = run(|| {
            tracing::debug!("noise");
            tracing::info!(context = "lab", "context opened");
            tracing::warn!("watch dropped");
            tracing::error!(reason = %"no route", "could not connect");
        });
        let lines = log.newest_first();
        let words: Vec<(&str, &str)> = lines
            .iter()
            .map(|l| (l.level.word(), l.message.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                ("ERROR", "could not connect reason=no route"),
                ("WARN", "watch dropped"),
                ("INFO", "context opened context=lab"),
            ]
        );
        assert!(
            lines[2].source.contains("applog_layer"),
            "{}",
            lines[2].source
        );
    }

    #[test]
    fn a_credential_in_a_field_never_reaches_the_log() {
        let log = run(|| tracing::warn!(detail = "password=CANARY-PW-9002", "sign in failed"));
        let line = &log.newest_first()[0];
        assert!(!line.message.contains("CANARY-PW-9002"), "{}", line.message);
    }
}
