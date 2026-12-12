//! Insights (Wave 40): the Vulnerabilities and Cost reads. Each is a value, `Unsupported` or a
//! typed error (rule A1); a not installed tool is a state of the value, not an empty list.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::{
    ContextId, CostGroup, CostReply, CostSourceStatus, CostWindow, QueryResult, ReportDetail,
    ReportKey, VulnOverview, VulnRead, vulnerability_overview,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

/// How a context's `OpenCost` source last answered, for Settings > Context (Wave 40).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CostSourceView {
    /// How the source answered; `None` until it was asked.
    pub status: Option<CostSourceStatus>,
    /// Why the source could not be asked at all (the read was unsupported or failed).
    pub error: Option<String>,
    /// Whether a check is in flight.
    pub checking: bool,
    /// When the last answer arrived.
    pub checked_at: Option<SystemTime>,
}

/// Each context's cost source, shared with the tickets that fill it.
pub(crate) type CostSources = Arc<Mutex<BTreeMap<String, CostSourceView>>>;

fn lock(sources: &CostSources) -> std::sync::MutexGuard<'_, BTreeMap<String, CostSourceView>> {
    sources.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Records what a read said about the source.
fn record(
    sources: &CostSources,
    context: &ContextId,
    result: &QueryResult<CostReply>,
    at: SystemTime,
) {
    let mut view = CostSourceView {
        checked_at: Some(at),
        ..CostSourceView::default()
    };
    match result {
        QueryResult::Value(s) => view.status = Some(s.value.source.clone()),
        QueryResult::Unsupported { reason } => view.error = Some(reason.clone()),
        QueryResult::Error(e) => view.error = Some(e.message.clone()),
    }
    lock(sources).insert(context.0.clone(), view);
}

impl Api {
    /// Reads the vulnerability report summaries and the running containers, once.
    pub fn vulnerability_reads(&self, context: &ContextId) -> Ticket<QueryResult<VulnRead>> {
        let span = tracing::info_span!("vulnerability_reads", context = %context);
        let read = self.backend.vulnerability_reads(context);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads one full report (opened from the list).
    pub fn vulnerability_report(
        &self,
        context: &ContextId,
        report: ReportKey,
    ) -> Ticket<QueryResult<ReportDetail>> {
        let span = tracing::info_span!("vulnerability_report", context = %context);
        let read = self.backend.vulnerability_report(context, report);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// The screen's rows and counts for what was read. Pure: no call is made. `None` when the
    /// read is not a list of reports (the caller shows that state's own words).
    pub fn vulnerability_overview(&self, read: &VulnRead, now: SystemTime) -> Option<VulnOverview> {
        match read {
            VulnRead::Reports {
                reports,
                running,
                unreadable,
            } => Some(vulnerability_overview(reports, running, unreadable, now)),
            VulnRead::NotInstalled { .. } | VulnRead::NotReadable { .. } => None,
        }
    }

    /// Reads `OpenCost`'s allocation for `window` and `group`, once. The Settings cost source row
    /// asks for the default window and grouping and shows only how the source answered.
    pub fn cost_reads(
        &self,
        context: &ContextId,
        window: CostWindow,
        group: CostGroup,
    ) -> Ticket<QueryResult<CostReply>> {
        let span = tracing::info_span!("cost_reads", context = %context);
        let read = self.backend.cost_allocations(context, window, group);
        let clock = Arc::clone(&self.clock);
        let sources = Arc::clone(&self.cost_sources);
        let context = context.clone();
        self.spawn_ticket(span, async move {
            let result = stamp_snapshot(read.await, clock.as_ref());
            record(&sources, &context, &result, clock.now());
            result
        })
    }

    /// How the cost source last answered for `context`; unchecked until a read or a check ran.
    /// Asks nothing (rule D6).
    pub fn cost_source(&self, context: &ContextId) -> CostSourceView {
        lock(&self.cost_sources)
            .get(context.as_str())
            .cloned()
            .unwrap_or_default()
    }

    /// Settings > Context > Cost source > Check: asks `OpenCost` once and records how it answered.
    pub fn cost_check(&self, context: &ContextId) {
        lock(&self.cost_sources)
            .entry(context.0.clone())
            .or_default()
            .checking = true;
        let _ignored = self.cost_reads(context, CostWindow::Week, CostGroup::Namespace);
    }
}
