//! Rule D7 for the MCP server: a client's token never reaches a log or a `Debug`.
//!
//! The test is alone in its binary because `tracing` keeps one interest cache per process. When
//! the only subscriber is a thread's own (`with_default`), a span first reached on another thread
//! is cached as "nobody listens" (tracing-core 0.1.36, `Rebuilder::JustOne`) and the subscriber
//! never sees it. Beside the other MCP tests that lost the session's span at random. Here the
//! subscriber is the process's, set before anything is logged, so it sees every thread.
#![cfg(all(unix, feature = "fixtures"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "clippy.toml lets tests unwrap and expect; helpers sit outside #[test] functions"
)]

use kubecortex_api::{Api, FixtureBackend};
use kubecortex_core::{Clock, ContextId};
use serde_json::json;
use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_hours(500_000)
    }
}

/// A subscriber that writes every span and event field into one string.
struct Capture {
    text: Arc<Mutex<String>>,
    next: AtomicU64,
}

struct Fields<'a>(&'a mut String);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        let mut text = self.text.lock().unwrap();
        let _ = write!(text, "[{}] ", span.metadata().name());
        span.record(&mut Fields(&mut text));
        tracing::span::Id::from_u64(self.next.fetch_add(1, Ordering::SeqCst))
    }
    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut Fields(&mut self.text.lock().unwrap()));
    }
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut text = self.text.lock().unwrap();
        let _ = write!(text, "[{}] ", event.metadata().target());
        event.record(&mut Fields(&mut text));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// One session over the socket: the hello with `presented`, `initialize`, one read. Returns what
/// the server answered, after the server has closed the connection.
fn one_session(socket: &Path, presented: &str) -> String {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut answers = BufReader::new(stream.try_clone().unwrap());
    let mut seen = String::new();
    let hello = json!({"lens_mcp_hello": 1, "token": presented});
    let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
    let read = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                      "params": {"name": "read_pods", "arguments": {"context": "staging-eu"}}});
    // The server answers a good hello with nothing, so the first answer is to `initialize`. A
    // refused client's later writes fail: the server has closed.
    for lines in [format!("{hello}\n{initialize}\n"), format!("{read}\n")] {
        let _refused = stream.write_all(lines.as_bytes());
        let _closed = answers.read_line(&mut seen);
    }
    let _closed = stream.shutdown(Shutdown::Write);
    let _end = answers.read_to_string(&mut seen);
    seen
}

#[test]
fn the_token_never_reaches_a_log_or_debug() {
    // derived: rule D7 (tokens never reach logs) and the brief: the token's Debug is redacted.
    let text = Arc::new(Mutex::new(String::new()));
    tracing::subscriber::set_global_default(Capture {
        text: Arc::clone(&text),
        next: AtomicU64::new(1),
    })
    .unwrap();
    let api = Api::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
            3600,
        ))),
        Arc::new(FixedClock),
        Arc::new(|| {}),
    )
    .unwrap();
    api.mcp_set_exposed(&ContextId("staging-eu".to_owned()), true);
    let (_, first) = api.mcp_add_client("editor").unwrap();
    let (id, token) = api.mcp_add_client("second").unwrap();
    let dir = std::env::temp_dir().join(format!("lens-mcp-log-{}", std::process::id()));
    let socket = api.mcp_start(&Api::mcp_default_socket(&dir)).unwrap();
    for (presented, answered) in [
        (token.expose(), true),
        ("wrong-token", false),
        (first.expose(), true),
    ] {
        let seen = one_session(&socket, presented);
        assert_eq!(seen.contains("\"id\":2"), answered, "{seen}");
    }
    // A client added by name in Settings and then revoked: its token reaches no log, no Debug
    // and no Activity line either (the brief of Wave 27: Add a client and Revoke).
    let (named_id, named) = api.mcp_add_named_client("desktop-agent").unwrap();
    assert!(one_session(&socket, named.expose()).contains("\"id\":2"));
    api.mcp_revoke_client(named_id).unwrap();
    assert!(!one_session(&socket, named.expose()).contains("\"id\":2"));
    assert!(api.mcp_stop());
    let _gone = std::fs::remove_dir_all(&dir);

    let logged = text.lock().unwrap().clone();
    assert!(
        logged.contains("mcp_session"),
        "the capture saw the sessions: {logged}"
    );
    assert!(!logged.contains(token.expose()), "{logged}");
    assert!(!logged.contains(first.expose()), "{logged}");
    assert!(!logged.contains(named.expose()), "{logged}");
    assert!(!format!("{:?}", api.mcp_activity()).contains(named.expose()));
    assert_eq!(format!("{token:?}"), "McpToken(redacted)");
    assert!(!format!("{:?}", api.mcp_clients()).contains(token.expose()));
    assert!(api.mcp_clients().iter().any(|c| c.id == id));
}
