//! The Hooks tab of a Helm release (Wave 39): the hooks Helm stored with a revision.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::{QueryResult, ReleaseHooks, ReleaseRef};

impl Api {
    /// The hooks stored with `revision` of `release`: name, kind, events, weight, delete policies
    /// and the last run. A revision that is not stored is an error naming it, never an empty list.
    pub fn release_hooks(
        &self,
        release: &ReleaseRef,
        revision: i64,
    ) -> Ticket<QueryResult<ReleaseHooks>> {
        let span = tracing::info_span!("release_hooks", release = %release, revision);
        let read = self.backend.release_hooks(release, revision);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }
}
