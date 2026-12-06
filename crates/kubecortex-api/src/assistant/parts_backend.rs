//! Assistant parts over a real backend and a caller's provider (task H7). The reads are the real
//! ones (`LiveReads`, the code behind every tool), bound to the backend and clock the caller
//! names, so a test can count what a turn does to a backend and script what the model asks for.

use super::AssistantParts;
use super::reads::{LiveReads, ReadDeps};
use super::turn::{ErrorSlot, ReadSource};
use crate::backend::ClusterBackend;
use kubecortex_core::Clock;
use kubecortex_llm::Provider;
use std::sync::Arc;

impl AssistantParts {
    /// Parts whose reads go to `backend` (stamped by `clock`) and whose model is `provider`.
    /// Pass the same backend and clock to `Api::new`: `Api::with_assistant` binds again and the
    /// first bind wins, so the reads and the app never differ. The host named in answers comes
    /// from the settings' endpoint.
    pub fn from_backend(
        backend: Arc<dyn ClusterBackend>,
        clock: Arc<dyn Clock>,
        provider: Arc<dyn Provider>,
    ) -> Self {
        let reads = LiveReads::default();
        reads.bind(ReadDeps { backend, clock });
        Self {
            provider: Some(provider),
            errors: ErrorSlot::default(),
            reads: Arc::new(reads),
            host: None,
        }
    }
}
