//! Everything an object's pane shows (Wave 25).

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use lensai_core::{ObjectDetails, ObjectRef, QueryResult};
use std::sync::Arc;

impl Api {
    /// Reads one object in full, as folding sections. A snapshot taken when the read finished
    /// (rule A2). It serves panes only: the assistant and MCP never get it.
    pub fn object_details(&self, target: &ObjectRef) -> Ticket<QueryResult<ObjectDetails>> {
        let span = tracing::info_span!(
            "object_details",
            context = %target.context,
            kind = %target.kind,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let read = self.backend.object_details(target);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }
}
