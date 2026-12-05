//! Log streaming: a request, a bounded ring the screen reads, and the sink a backend writes to
//! (rules D2 to D5).
//!
//! The ring keeps the newest lines. When the screen falls behind, the oldest lines are dropped
//! and counted, so "N lines dropped" can be shown and nothing is lost silently (rule D3).

use crate::backend::{BoxFuture, Repaint};
use lensai_core::{ContextId, LineFrom, LogLine, LogNotice, StreamState, sanitize_log_text};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::task::JoinHandle;

/// How many lines a stream keeps before dropping the oldest (rule D3).
pub const DEFAULT_LOG_CAPACITY: usize = 20_000;

/// What to stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRequest {
    /// The context of the pod.
    pub context: ContextId,
    /// The pod's namespace.
    pub namespace: String,
    /// The pod's name.
    pub pod: String,
    /// The container; `None` lets the backend pick the pod's only or default container.
    pub container: Option<String>,
    /// Stream the previous (terminated) instance of the container instead of the current one.
    pub previous: bool,
    /// Start from the last this many lines; `None` starts from the beginning.
    pub tail_lines: Option<u32>,
    /// Start each line with the time the node recorded it. A workload's merged stream needs it.
    pub timestamps: bool,
}

struct Inner {
    lines: VecDeque<Arc<LogLine>>,
    /// The `seq` the next line gets. Starts at 1.
    next_seq: u64,
    capacity: usize,
    state: StreamState,
    notice: Option<LogNotice>,
}

struct Shared {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    repaint: Repaint,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        (self.repaint)();
    }
}

/// Where a backend writes a log stream. Cheap to clone.
#[derive(Clone)]
pub struct LogSink {
    shared: Arc<Shared>,
}

impl LogSink {
    /// Adds one line. Control characters other than tab are removed first (rule D5). When the
    /// ring is full the oldest line is dropped. A first line moves a connecting stream to open.
    ///
    /// The kubelet's own "unable to retrieve container logs" answer (see [`LogNotice`]) is not a
    /// line: it sets the stream's notice instead, and the next real line clears it.
    pub fn line(&self, text: String) {
        self.line_from(text, None);
    }

    /// [`LogSink::line`] for a merged stream, with where the line came from.
    pub(crate) fn line_from(&self, text: String, from: Option<LineFrom>) {
        let text = sanitize_log_text(text);
        {
            let mut inner = self.shared.lock();
            if lensai_core::is_kubelet_restart_line(&text) {
                inner.notice = Some(LogNotice::ContainerRestarting);
                drop(inner);
                self.shared.changed();
                return;
            }
            inner.notice = None;
            let seq = inner.next_seq;
            inner.next_seq = seq.saturating_add(1);
            while inner.lines.len() >= inner.capacity {
                inner.lines.pop_front();
            }
            inner.lines.push_back(Arc::new(LogLine { seq, text, from }));
            if inner.state == StreamState::Connecting {
                inner.state = StreamState::Open;
            }
        }
        self.shared.changed();
    }

    /// Reports the stream's state.
    pub fn state(&self, state: StreamState) {
        self.shared.lock().state = state;
        self.shared.changed();
    }

    /// The backend future ended. A stream that was not already ended or failed is now ended,
    /// never left looking open (rule A2).
    fn finish(&self) {
        let ended = {
            let mut inner = self.shared.lock();
            match inner.state {
                StreamState::Connecting | StreamState::Open => {
                    inner.state = StreamState::Ended;
                    true
                }
                StreamState::Ended | StreamState::Failed(_) => false,
            }
        };
        if ended {
            self.shared.changed();
        }
    }
}

/// A running log stream. The screen reads it each frame; dropping it cancels the stream and
/// closes the server connection (rule D4).
pub struct LogStream {
    shared: Arc<Shared>,
    task: Option<JoinHandle<()>>,
}

impl LogStream {
    /// Starts the stream on `handle` (if the runtime still exists) with a ring of `capacity`
    /// lines, at least one.
    pub(crate) fn spawn(
        handle: Option<&tokio::runtime::Handle>,
        capacity: usize,
        repaint: Repaint,
        start: impl FnOnce(LogSink) -> BoxFuture,
        span: tracing::Span,
    ) -> Self {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                lines: VecDeque::new(),
                next_seq: 1,
                capacity: capacity.max(1),
                state: StreamState::Connecting,
                notice: None,
            }),
            generation: AtomicU64::new(0),
            repaint,
        });
        let sink = LogSink {
            shared: Arc::clone(&shared),
        };
        let fut = start(sink.clone());
        let task = handle.map(|handle| {
            handle.spawn(tracing::Instrument::instrument(
                async move {
                    fut.await;
                    sink.finish();
                },
                span,
            ))
        });
        Self { shared, task }
    }

    /// The lines after `seq` that are still held (`0` asks for everything held), and how many
    /// lines after `seq` were dropped before the first one returned. A screen that has drawn up
    /// to `seq` shows "N lines dropped" when the count is above zero, then continues from the
    /// last line returned.
    pub fn lines_after(&self, seq: u64) -> (Vec<Arc<LogLine>>, u64) {
        let inner = self.shared.lock();
        let first_held = inner.lines.front().map_or(inner.next_seq, |l| l.seq);
        let wanted = seq.saturating_add(1);
        let dropped = first_held.saturating_sub(wanted);
        let skip = usize::try_from(wanted.saturating_sub(first_held)).unwrap_or(usize::MAX);
        let lines = inner.lines.iter().skip(skip).cloned().collect();
        (lines, dropped)
    }

    /// Where the stream is in its life.
    pub fn state(&self) -> StreamState {
        self.shared.lock().state.clone()
    }

    /// What the kubelet said about the container instead of giving its logs, if it did and no
    /// line has arrived since. `None` is the normal case.
    pub fn notice(&self) -> Option<LogNotice> {
        self.shared.lock().notice.clone()
    }

    /// Goes up by one each time a line arrives or the state changes, so a screen can skip
    /// unchanged frames.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }
}

impl Drop for LogStream {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backend_future_that_returns_ends_an_open_stream() {
        // provenance: derived from rule A2: a stream whose source is gone never keeps looking
        // open. The backend here writes one line and returns without reporting a state.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let stream = LogStream::spawn(
            Some(runtime.handle()),
            4,
            Arc::new(|| {}),
            |sink| {
                Box::pin(async move {
                    sink.line("only line".to_owned());
                })
            },
            tracing::Span::none(),
        );
        assert_eq!(stream.state(), StreamState::Connecting);
        runtime.block_on(tokio::task::yield_now());
        assert_eq!(stream.state(), StreamState::Ended);
        assert_eq!(stream.lines_after(0).0.len(), 1);
    }

    #[test]
    fn the_kubelets_restart_line_is_a_typed_notice_never_a_log_line() {
        // observed: kind cluster, node image kindest/node:v1.30.0, 2026-11-29 (docs/plans/wave-7c-e2e.md item 6):
        // while a crash-looping container is replaced, the kubelet answers a log request with the
        // single line `unable to retrieve container logs for containerd://<id>`. It is the
        // kubelet speaking, not the container, so the ring must not hold it as a log line.
        let stream = LogStream::spawn(
            None,
            8,
            Arc::new(|| {}),
            |sink| {
                sink.line("real line".to_owned());
                sink.line(
                    "unable to retrieve container logs for containerd://3f9ac2d1e07b".to_owned(),
                );
                Box::pin(async {})
            },
            tracing::Span::none(),
        );
        let (lines, _) = stream.lines_after(0);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].text, "real line");
        assert_eq!(stream.notice(), Some(LogNotice::ContainerRestarting));
    }

    #[test]
    fn a_container_that_prints_something_similar_keeps_its_line() {
        // derived: only the kubelet's exact shape (runtime://hex id and nothing else) is the
        // notice; a longer or different line is the container's own text (rule A1: no guessing).
        let stream = LogStream::spawn(
            None,
            8,
            Arc::new(|| {}),
            |sink| {
                sink.line("unable to retrieve container logs for the payment ledger".to_owned());
                sink.line(
                    "unable to retrieve container logs for containerd://xyz extra".to_owned(),
                );
                Box::pin(async {})
            },
            tracing::Span::none(),
        );
        assert_eq!(stream.lines_after(0).0.len(), 2);
        assert_eq!(stream.notice(), None);
    }

    #[test]
    fn a_real_line_after_the_notice_clears_it() {
        // derived: logs flowing again means the container is no longer restarting.
        let stream = LogStream::spawn(
            None,
            8,
            Arc::new(|| {}),
            |sink| {
                sink.line("unable to retrieve container logs for containerd://ab12".to_owned());
                sink.line("back".to_owned());
                Box::pin(async {})
            },
            tracing::Span::none(),
        );
        assert_eq!(stream.notice(), None);
        assert_eq!(stream.lines_after(0).0.len(), 1);
    }

    #[test]
    fn a_ring_of_zero_is_a_ring_of_one() {
        // provenance: derived from the documented "at least one line" capacity.
        let stream = LogStream::spawn(
            None,
            0,
            Arc::new(|| {}),
            |sink| {
                sink.line("a".to_owned());
                sink.line("b".to_owned());
                Box::pin(async {})
            },
            tracing::Span::none(),
        );
        let (lines, dropped) = stream.lines_after(0);
        assert_eq!((lines.len(), dropped), (1, 1));
        assert_eq!(lines[0].text, "b");
    }
}
