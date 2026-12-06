//! A revealed value never reaches `Debug`, the log, a toast or the accessibility tree once it is
//! hidden (rule D7). The sentinel is a fictional string the scripted scenario returns.

use super::rig::{
    SENTINEL, Script, app, backend, open_detail, open_secrets, press_confirm, see, shown,
};
use egui_kittest::kittest::Queryable;
use kubecortex_api::RevealBehavior;

#[test]
fn the_value_is_in_no_debug_output_while_shown_or_after() {
    let mut r = app(backend(&Script::mock(RevealBehavior::Allow)), &[]);
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "payments-gateway-db");
    open_detail(&mut r.h, "payments-gateway-db");
    r.h.get_by_label("Reveal key password").click();
    see(&mut r.h, "Reveal secret value?");
    press_confirm(&mut r.h);
    see(&mut r.h, SENTINEL);
    let while_shown = r.h.state().state_debug();
    assert!(!while_shown.contains(SENTINEL), "Debug leaked the value");
    r.h.get_by_label("Hide key password").click();
    r.h.run_steps(3);
    assert!(!shown(&r.h, SENTINEL));
    assert!(!r.h.state().state_debug().contains(SENTINEL));
}

/// Everything tracing emits in this process, from every thread, at every level.
static LOG: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

struct Sink;

impl std::io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut log) = LOG.lock() {
            log.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_value_is_in_no_log_line_but_the_reveal_is_traced() {
    use tracing_subscriber::fmt::format::FmtSpan;
    // Another test may have set a subscriber first; this one is only a capture, so either is fine.
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_span_events(FmtSpan::FULL)
        .with_ansi(false)
        .with_writer(|| Sink)
        .try_init();
    let mut r = app(backend(&Script::mock(RevealBehavior::Allow)), &[]);
    open_secrets(&mut r.h, egui::Key::Num1);
    see(&mut r.h, "payments-gateway-db");
    open_detail(&mut r.h, "payments-gateway-db");
    r.h.get_by_label("Reveal key password").click();
    see(&mut r.h, "Reveal secret value?");
    press_confirm(&mut r.h);
    see(&mut r.h, SENTINEL);
    r.h.get_by_label("Hide key password").click();
    r.h.run_steps(3);
    let log = LOG.lock().map(|l| String::from_utf8_lossy(&l).into_owned());
    let log = log.unwrap_or_default();
    // Positive control: the capture works and sees the reveal's own span.
    assert!(
        log.contains("reveal"),
        "the capture saw nothing: {log:.300}"
    );
    assert!(!log.contains(SENTINEL), "a log line carries the value");
}
