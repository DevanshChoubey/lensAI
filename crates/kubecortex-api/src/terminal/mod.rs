//! Terminal sessions: a bounded byte ring the screen reads, the sink and input queue a backend
//! uses, and the session handle that closes the connection when dropped (rules D2 to D5).
//!
//! Output is a byte ring like the log ring: when the screen falls behind, the oldest bytes are
//! dropped and counted, so "N bytes dropped" can be shown and nothing is lost silently (D3).
//! Input is a bounded queue and `write` never blocks: a full queue is an error the screen shows.

mod local;
mod shell;

#[cfg(test)]
pub(crate) use local::bench;
pub use local::{LocalEnv, LocalTerminalConfig};
pub(crate) use local::{LocalPlan, Program, failure, is_powershell, run_local};
pub(crate) use shell::{
    Attempt, ExecFailure, Selection, classify, first_shell, no_shell_state, tidy,
};
pub use shell::{ExecCommand, ExecError, SHELLS};

use crate::backend::{BoxFuture, ClusterBackend, Repaint};
use kubecortex_core::{Clock, NoShell, ObjectRef, QueryError, TermSize, TermState, TerminalKind};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// How many bytes of output a session keeps before dropping the oldest (rule D3).
pub const DEFAULT_TERMINAL_BUFFER: usize = 1024 * 1024;
/// The largest piece the ring stores at once; longer writes are split.
pub const MAX_OUTPUT_CHUNK: usize = 16 * 1024;
/// The most bytes one `write` accepts. A paste longer than this is refused, not cut (rule D5).
pub const MAX_WRITE: usize = 64 * 1024;
/// How many pending inputs a session queues before `write` reports it is full.
const INPUT_QUEUE: usize = 256;

/// Why a write or resize was not queued. Visible to the user; input is never dropped silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TermWriteError {
    /// The session cannot take more input right now (the connection is slower than the typing).
    #[error("the terminal is not keeping up; the input was not sent")]
    Full,
    /// The session ended or failed, so nothing is listening.
    #[error("the session has ended; the input was not sent")]
    Closed,
    /// More than [`MAX_WRITE`] bytes at once.
    #[error("that is more than {MAX_WRITE} bytes at once; it was not sent")]
    TooLong,
}

/// One thing the user sent to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermInput {
    /// Bytes typed or pasted.
    Bytes(Vec<u8>),
    /// The terminal was resized.
    Resize(TermSize),
}

/// What a backend needs to run a command in a container with a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    /// The pod.
    pub target: ObjectRef,
    /// The container.
    pub container: String,
    /// What to run: a shell chosen from [`SHELLS`], or an exact command.
    pub command: ExecCommand,
    /// The size to start at.
    pub size: TermSize,
}

/// What a backend's exec future owns: the user's input and the output ring.
pub struct TermIo {
    /// Input from the user, in order.
    pub input: mpsc::Receiver<TermInput>,
    /// Where output goes.
    pub output: TermSink,
}

struct Chunk {
    /// Bytes received before this chunk.
    start: u64,
    bytes: Arc<[u8]>,
}

struct Inner {
    chunks: VecDeque<Chunk>,
    held: usize,
    /// Bytes ever received.
    total: u64,
    capacity: usize,
    state: TermState,
}

struct Shared {
    inner: Mutex<Inner>,
    generation: AtomicU64,
    repaint: Repaint,
    clock: Arc<dyn Clock>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        (self.repaint)();
    }

    fn set_state(&self, state: TermState) {
        self.lock().state = state;
        self.changed();
    }
}

/// Where a backend writes a session's output and state. Cheap to clone.
#[derive(Clone)]
pub struct TermSink {
    shared: Arc<Shared>,
}

impl TermSink {
    /// Adds output bytes. The first bytes move a connecting session to open. When the ring is
    /// full the oldest bytes are dropped and counted.
    pub fn bytes(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        {
            let mut inner = self.shared.lock();
            for piece in data.chunks(MAX_OUTPUT_CHUNK) {
                while inner.held.saturating_add(piece.len()) > inner.capacity {
                    let Some(old) = inner.chunks.pop_front() else {
                        break;
                    };
                    inner.held = inner.held.saturating_sub(old.bytes.len());
                }
                let start = inner.total;
                inner.total = inner.total.saturating_add(piece.len() as u64);
                inner.held = inner.held.saturating_add(piece.len());
                inner.chunks.push_back(Chunk {
                    start,
                    bytes: Arc::from(piece),
                });
            }
            if inner.state == TermState::Connecting {
                inner.state = TermState::Open;
            }
        }
        self.shared.changed();
    }

    /// The connection is up.
    pub fn opened(&self) {
        let mut inner = self.shared.lock();
        if inner.state == TermState::Connecting {
            inner.state = TermState::Open;
            drop(inner);
            self.shared.changed();
        }
    }

    /// The session ended, with the concrete reason ("the pod was deleted").
    pub fn ended(&self, reason: impl Into<String>) {
        let at = self.shared.clock.now();
        self.shared.set_state(TermState::Ended {
            at,
            reason: reason.into(),
        });
    }

    /// The session could not start or broke.
    pub fn failed(&self, error: QueryError) {
        self.shared.set_state(TermState::Failed(error));
    }

    /// The container has no shell: nothing was run in it.
    pub fn no_shell(&self, found: NoShell) {
        self.shared.set_state(TermState::NoShell(found));
    }

    /// The backend future returned. A session that was not already ended or failed is now ended
    /// or failed, never left looking open (rule A2).
    fn finish(&self, result: &Result<(), QueryError>) {
        let state = self.shared.lock().state.clone();
        match (state, result) {
            (TermState::Ended { .. } | TermState::Failed(_) | TermState::NoShell(_), _) => {}
            (TermState::Connecting, Err(error)) => self.failed(error.clone()),
            (TermState::Open, Err(error)) => {
                self.ended(format!("connection lost: {}", error.message));
            }
            (TermState::Connecting | TermState::Open, Ok(())) => {
                self.ended("the connection closed");
            }
        }
    }
}

/// What a read of the ring found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermOutput {
    /// The new bytes, in order.
    pub bytes: Vec<u8>,
    /// Pass this to the next read.
    pub next: u64,
    /// Bytes that arrived after the offset asked for but were dropped before they were read.
    pub missed: u64,
}

/// What became of a node shell's debug pod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeShellCleanup {
    /// The session has no debug pod.
    NotNeeded,
    /// The pod exists and is deleted when the session closes.
    OnClose,
    /// The delete was sent and has not answered.
    Pending,
    /// The pod is deleted.
    Deleted,
    /// The pod could not be deleted. It is a leftover: offer to delete it again.
    Failed(QueryError),
}

/// The debug pod a node-shell session must delete exactly once.
pub(crate) struct PodCleanup {
    pub(crate) backend: Arc<dyn ClusterBackend>,
    pub(crate) handle: tokio::runtime::Handle,
    pub(crate) pod: ObjectRef,
    /// Pods owned by live sessions, so the leftover list leaves them out.
    pub(crate) owned: Arc<Mutex<Vec<ObjectRef>>>,
    pub(crate) repaint: Repaint,
}

pub(crate) struct CleanupCell {
    guard: Mutex<Option<PodCleanup>>,
    status: Mutex<NodeShellCleanup>,
}

impl CleanupCell {
    pub(crate) fn new(cleanup: Option<PodCleanup>) -> Arc<Self> {
        let initial = if cleanup.is_some() {
            NodeShellCleanup::OnClose
        } else {
            NodeShellCleanup::NotNeeded
        };
        Arc::new(Self {
            guard: Mutex::new(cleanup),
            status: Mutex::new(initial),
        })
    }

    pub(crate) fn status(&self) -> NodeShellCleanup {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, status: NodeShellCleanup) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    /// Sends the delete, once. Later calls do nothing.
    pub(crate) fn run(self: &Arc<Self>) {
        let taken = self
            .guard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(cleanup) = taken else {
            return;
        };
        self.set(NodeShellCleanup::Pending);
        let cell = Arc::clone(self);
        let handle = cleanup.handle.clone();
        let _detached = handle.spawn(async move {
            let result = cleanup.backend.delete_node_shell_pod(&cleanup.pod).await;
            cleanup
                .owned
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|p| p != &cleanup.pod);
            match result {
                Ok(()) => cell.set(NodeShellCleanup::Deleted),
                Err(error) => {
                    tracing::warn!(pod = %cleanup.pod.name, "node shell pod was not deleted");
                    cell.set(NodeShellCleanup::Failed(error));
                }
            }
            (cleanup.repaint)();
        });
    }
}

/// What a session is made of, besides the backend future it runs.
pub(crate) struct SessionSetup<'a> {
    /// The runtime to run it on; `None` when the runtime is gone.
    pub(crate) handle: Option<&'a tokio::runtime::Handle>,
    pub(crate) kind: TerminalKind,
    /// The ring's size in bytes, at least one chunk.
    pub(crate) capacity: usize,
    pub(crate) repaint: Repaint,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) cleanup: Arc<CleanupCell>,
}

/// A running terminal session. The screen reads output each frame and writes input; dropping it
/// closes the connection (rule D4) and, for a node shell, deletes the debug pod.
pub struct TerminalSession {
    kind: TerminalKind,
    shared: Arc<Shared>,
    input: mpsc::Sender<TermInput>,
    task: Option<JoinHandle<()>>,
    cleanup: Arc<CleanupCell>,
}

impl TerminalSession {
    /// Starts the session on `handle` (if the runtime still exists) with a ring of `capacity`
    /// bytes, at least one chunk.
    pub(crate) fn spawn(
        setup: SessionSetup<'_>,
        start: impl FnOnce(TermIo) -> BoxFuture<Result<(), QueryError>>,
        span: tracing::Span,
    ) -> Self {
        let SessionSetup {
            handle,
            kind,
            capacity,
            repaint,
            clock,
            cleanup,
        } = setup;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                chunks: VecDeque::new(),
                held: 0,
                total: 0,
                capacity: capacity.max(MAX_OUTPUT_CHUNK),
                state: TermState::Connecting,
            }),
            generation: AtomicU64::new(0),
            repaint,
            clock,
        });
        let sink = TermSink {
            shared: Arc::clone(&shared),
        };
        let (input, rx) = mpsc::channel(INPUT_QUEUE);
        let fut = start(TermIo {
            input: rx,
            output: sink.clone(),
        });
        let after = Arc::clone(&cleanup);
        let task = handle.map(|handle| {
            handle.spawn(tracing::Instrument::instrument(
                async move {
                    let result = fut.await;
                    sink.finish(&result);
                    after.run();
                },
                span,
            ))
        });
        Self {
            kind,
            shared,
            input,
            task,
            cleanup,
        }
    }

    /// A session that never started: it is `Failed` from the first frame.
    pub(crate) fn failed(
        kind: TerminalKind,
        repaint: Repaint,
        clock: Arc<dyn Clock>,
        error: QueryError,
    ) -> Self {
        let session = Self::spawn(
            SessionSetup {
                handle: None,
                kind,
                capacity: MAX_OUTPUT_CHUNK,
                repaint,
                clock,
                cleanup: CleanupCell::new(None),
            },
            |_io| Box::pin(async { Ok(()) }),
            tracing::Span::none(),
        );
        session.shared.set_state(TermState::Failed(error));
        session
    }

    /// What the tab is attached to.
    pub fn kind(&self) -> &TerminalKind {
        &self.kind
    }

    /// Where the session is in its life.
    pub fn state(&self) -> TermState {
        self.shared.lock().state.clone()
    }

    /// Goes up by one each time output arrives or the state changes.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    /// The output after byte `offset` (`0` asks for everything held), the offset to ask for
    /// next, and how many bytes were dropped before they could be read.
    pub fn read_from(&self, offset: u64) -> TermOutput {
        let inner = self.shared.lock();
        let first = inner.chunks.front().map_or(inner.total, |c| c.start);
        let offset = offset.min(inner.total);
        let missed = first.saturating_sub(offset);
        let from = offset.max(first);
        let mut bytes = Vec::new();
        for chunk in &inner.chunks {
            let end = chunk.start.saturating_add(chunk.bytes.len() as u64);
            if end <= from {
                continue;
            }
            let skip = usize::try_from(from.saturating_sub(chunk.start)).unwrap_or(0);
            if let Some(part) = chunk.bytes.get(skip..) {
                bytes.extend_from_slice(part);
            }
        }
        TermOutput {
            bytes,
            next: inner.total,
            missed,
        }
    }

    /// How many output bytes were dropped from the ring so far.
    pub fn dropped_bytes(&self) -> u64 {
        let inner = self.shared.lock();
        inner.chunks.front().map_or(inner.total, |c| c.start)
    }

    /// Queues input. Never blocks. A refusal is returned for the screen to show.
    ///
    /// # Errors
    ///
    /// [`TermWriteError`] when the input is too long, the queue is full or the session ended.
    pub fn write(&self, bytes: &[u8]) -> Result<(), TermWriteError> {
        if bytes.len() > MAX_WRITE {
            return Err(TermWriteError::TooLong);
        }
        self.queue(TermInput::Bytes(bytes.to_vec()))
    }

    /// Tells the remote terminal its new size.
    ///
    /// # Errors
    ///
    /// [`TermWriteError`] when the queue is full or the session ended.
    pub fn resize(&self, size: TermSize) -> Result<(), TermWriteError> {
        self.queue(TermInput::Resize(size))
    }

    fn queue(&self, input: TermInput) -> Result<(), TermWriteError> {
        if !self.state().is_live() {
            return Err(TermWriteError::Closed);
        }
        self.input.try_send(input).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => TermWriteError::Full,
            mpsc::error::TrySendError::Closed(_) => TermWriteError::Closed,
        })
    }

    /// Closes the connection now. A node shell's debug pod is then deleted (once, even if
    /// `close` runs and the session is dropped too).
    pub fn close(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if self.state().is_live() {
            TermSink {
                shared: Arc::clone(&self.shared),
            }
            .ended("closed by you");
        }
        self.cleanup.run();
    }

    /// What became of the debug pod, for a node shell.
    pub fn cleanup(&self) -> NodeShellCleanup {
        self.cleanup.status()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.cleanup.run();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{QueryErrorKind, Target};
    use std::time::{Duration, UNIX_EPOCH};

    struct Fixed;

    impl Clock for Fixed {
        fn now(&self) -> std::time::SystemTime {
            UNIX_EPOCH + Duration::from_secs(1_000)
        }
    }

    fn session(
        capacity: usize,
        start: impl FnOnce(TermIo) -> BoxFuture<Result<(), QueryError>>,
    ) -> (tokio::runtime::Runtime, TerminalSession) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let session = TerminalSession::spawn(
            SessionSetup {
                handle: Some(runtime.handle()),
                kind: TerminalKind::Local {
                    context: kubecortex_core::ContextId("c".to_owned()),
                },
                capacity,
                repaint: Arc::new(|| {}),
                clock: Arc::new(Fixed),
                cleanup: CleanupCell::new(None),
            },
            start,
            tracing::Span::none(),
        );
        (runtime, session)
    }

    fn error(kind: QueryErrorKind, message: &str) -> QueryError {
        QueryError {
            kind,
            target: Target {
                context: kubecortex_core::ContextId("c".to_owned()),
                namespace: None,
                kind: "Pod".to_owned(),
                name: None,
            },
            message: message.to_owned(),
        }
    }

    #[test]
    fn the_ring_is_bounded_and_counts_what_it_dropped() {
        // provenance: derived from rule D3 (bounded buffers that count what they drop) and the
        // documented chunking: 100,000 bytes into a ring of one 16,384-byte chunk keeps only the
        // newest whole chunk; the byte count of what was dropped is exact.
        let total = 100_000_usize;
        let (runtime, session) = session(MAX_OUTPUT_CHUNK, move |io| {
            Box::pin(async move {
                io.output.bytes(&vec![b'a'; total]);
                Ok(())
            })
        });
        runtime.block_on(tokio::task::yield_now());
        let out = session.read_from(0);
        assert!(out.bytes.len() <= MAX_OUTPUT_CHUNK, "{}", out.bytes.len());
        assert_eq!(out.next, total as u64);
        assert_eq!(out.missed + out.bytes.len() as u64, total as u64);
        assert_eq!(session.dropped_bytes(), out.missed);
        // Asking again from where it left off finds nothing new and nothing missed.
        let again = session.read_from(out.next);
        assert_eq!((again.bytes.is_empty(), again.missed), (true, 0));
    }

    #[test]
    fn a_reader_that_keeps_up_misses_nothing() {
        // provenance: derived from rule D3: only an overflowing ring drops bytes.
        let (runtime, session) = session(DEFAULT_TERMINAL_BUFFER, |io| {
            Box::pin(async move {
                io.output.bytes(b"hello ");
                io.output.bytes(b"world");
                Ok(())
            })
        });
        runtime.block_on(tokio::task::yield_now());
        let first = session.read_from(0);
        assert_eq!(
            (first.bytes.as_slice(), first.missed),
            (&b"hello world"[..], 0)
        );
        assert_eq!(session.dropped_bytes(), 0);
    }

    #[test]
    fn input_is_bounded_and_refusals_are_visible() {
        // provenance: derived from rule D3 and the documented write contract: a paste over 64 KiB
        // is refused whole, a full queue says so, and nothing blocks.
        let (_runtime, session) = session(MAX_OUTPUT_CHUNK, |io| {
            // Holds the input but never reads it, so the queue fills.
            Box::pin(async move {
                let _held = io;
                std::future::pending::<Result<(), QueryError>>().await
            })
        });
        assert_eq!(
            session.write(&vec![0; MAX_WRITE + 1]),
            Err(TermWriteError::TooLong)
        );
        let mut refused = None;
        for _ in 0..(INPUT_QUEUE + 8) {
            if let Err(error) = session.write(b"x") {
                refused = Some(error);
                break;
            }
        }
        assert_eq!(refused, Some(TermWriteError::Full));
    }

    #[test]
    fn how_the_backend_ends_decides_the_final_state() {
        // provenance: derived from rule A2: a session never keeps looking open once its source is
        // gone, and the reason is concrete.
        let (runtime, failed) = session(MAX_OUTPUT_CHUNK, |_io| {
            Box::pin(async { Err(error(QueryErrorKind::ConnectionFailed, "no route")) })
        });
        runtime.block_on(tokio::task::yield_now());
        assert!(matches!(failed.state(), TermState::Failed(e) if e.message == "no route"));

        let (runtime, lost) = session(MAX_OUTPUT_CHUNK, |io| {
            Box::pin(async move {
                io.output.bytes(b"x");
                Err(error(QueryErrorKind::ConnectionFailed, "reset"))
            })
        });
        runtime.block_on(tokio::task::yield_now());
        assert!(matches!(
            lost.state(),
            TermState::Ended { reason, .. } if reason == "connection lost: reset"
        ));

        let (runtime, closed) = session(MAX_OUTPUT_CHUNK, |_io| Box::pin(async { Ok(()) }));
        runtime.block_on(tokio::task::yield_now());
        assert!(matches!(
            closed.state(),
            TermState::Ended { reason, .. } if reason == "the connection closed"
        ));
    }

    #[test]
    fn dropping_the_session_drops_the_backend_future() {
        // provenance: derived from rule D4: dropping a session closes the server connection, so
        // the backend future must be dropped promptly.
        struct Flag(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Flag(Arc::clone(&dropped));
        let (runtime, session) = session(MAX_OUTPUT_CHUNK, move |_io| {
            Box::pin(async move {
                let _flag = flag;
                std::future::pending::<()>().await;
                Ok(())
            })
        });
        runtime.block_on(tokio::task::yield_now());
        assert!(!dropped.load(Ordering::SeqCst));
        drop(session);
        runtime.block_on(tokio::task::yield_now());
        assert!(dropped.load(Ordering::SeqCst));
    }
}
