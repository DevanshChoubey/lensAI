//! The latch behind [`Step::Until`](super::Step::Until).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

/// A latch a test opens to let a scripted watch go on (`Step::Until`). Clones share one latch;
/// two gates are equal when they are the same latch.
#[derive(Debug, Clone, Default)]
pub struct Gate(Arc<GateState>);

#[derive(Debug, Default)]
struct GateState {
    open: AtomicBool,
    changed: Notify,
}

impl Gate {
    /// A closed gate.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the gate for good: every watch waiting on it goes on.
    pub fn open(&self) {
        self.0.open.store(true, Ordering::SeqCst);
        self.0.changed.notify_waiters();
    }

    /// Closes the gate again, so a watch started later waits on it again (a test that needs a
    /// restarted watch to stay pending while the first one's answer is still shown).
    pub fn close(&self) {
        self.0.open.store(false, Ordering::SeqCst);
    }

    /// Returns once the gate is open.
    pub(super) async fn opened(&self) {
        loop {
            let notified = self.0.changed.notified();
            if self.0.open.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }
}

impl PartialEq for Gate {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Gate {}
