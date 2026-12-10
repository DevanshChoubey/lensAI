//! Best practice (Wave 39): the one-shot read of what the checks run on, and the report over it
//! with the user's skips. The screen and the workload panes take their rows from the same
//! [`CheckReport`], so a count on one cannot differ from the other.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::{
    CheckInputs, CheckReport, CheckSkips, ContextId, QueryResult, ReadScope, run_checks,
};

impl Api {
    /// Reads the workloads' pod templates and the disruption budgets' selectors.
    pub fn best_practice_reads(
        &self,
        context: &ContextId,
        scope: &ReadScope,
    ) -> Ticket<QueryResult<CheckInputs>> {
        let span = tracing::info_span!("best_practice_reads", context = %context);
        let read = self.backend.check_inputs(context, scope.clone());
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// The checks over what was read, with `skips` applied. Pure: no call is made.
    pub fn best_practice(&self, inputs: &CheckInputs, skips: &CheckSkips) -> CheckReport {
        run_checks(inputs, skips)
    }
}
