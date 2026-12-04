//! One-shot reads and the streams behind the pod detail panel: pod, YAML, events, logs.

use super::{Api, Ticket, Watch};
use crate::logs::{DEFAULT_LOG_CAPACITY, LogRequest, LogStream};
use lensai_core::{
    Clock, ContextId, EventRow, Freshness, NamespaceScope, ObjectRef, PodDetail, QueryResult,
};

impl Api {
    /// Reads one pod with its detail. The value is a snapshot taken when the read finished
    /// (rule A2).
    pub fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<PodDetail>> {
        let span = tracing::info_span!("get_pod", context = %context, namespace, name);
        let read = self.backend.get_pod(context, namespace, name);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads one object as YAML, `managedFields` removed and every other field kept (rule A9).
    /// The value is a snapshot taken when the read finished.
    pub fn get_yaml(&self, target: &ObjectRef) -> Ticket<QueryResult<String>> {
        let span = tracing::info_span!(
            "get_yaml",
            context = %target.context,
            kind = %target.kind,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let read = self.backend.get_yaml(target);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Starts watching events in `scope`, only those about `involved` when given. Dropping the
    /// [`Watch`] stops it.
    pub fn watch_events(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
        involved: Option<ObjectRef>,
    ) -> Watch<EventRow> {
        let slot = crate::backend::Slot::new();
        let sink = self.sink(&slot);
        let span = tracing::info_span!("watch", kind = "Event", context = %context, scope = ?scope);
        let fut = self
            .backend
            .watch_events(context.clone(), scope, involved, sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }

    /// What the pods of `namespaces` (empty: of every namespace) use now, from the metrics server.
    pub fn pods_usage(
        &self,
        context: &ContextId,
        namespaces: Vec<String>,
    ) -> Ticket<crate::PodsUsage> {
        let span = tracing::info_span!("pods_usage", context = %context);
        let scopes = if namespaces.is_empty() {
            vec![None]
        } else {
            namespaces.into_iter().map(Some).collect()
        };
        let reads: Vec<_> = scopes
            .into_iter()
            .map(|ns: Option<String>| (ns.clone(), self.backend.pods_usage(context, ns)))
            .collect();
        self.spawn_ticket(span, async move {
            let mut all = crate::PodsUsage::default();
            for (namespace, read) in reads {
                all.add(namespace, read.await);
            }
            all
        })
    }

    /// Starts one merged stream of the logs of every pod and container of a `Deployment`,
    /// `StatefulSet`, `DaemonSet` or `Job`. `pick` names the pods to read; `None` reads the newest.
    /// Dropping the result cancels every stream.
    pub fn workload_logs(
        &self,
        workload: &ObjectRef,
        pick: Option<std::collections::BTreeSet<String>>,
    ) -> crate::WorkloadLogs {
        crate::WorkloadLogs::start(
            self.handle(),
            std::sync::Arc::clone(&self.backend),
            std::sync::Arc::clone(&self.repaint),
            workload.clone(),
            pick,
        )
    }

    /// Starts streaming a pod's logs into a ring of 20,000 lines. Dropping the [`LogStream`]
    /// cancels it.
    pub fn stream_logs(&self, request: LogRequest) -> LogStream {
        self.stream_logs_with_capacity(request, DEFAULT_LOG_CAPACITY)
    }

    /// Like [`Api::stream_logs`] with a ring of `capacity` lines (at least one).
    pub fn stream_logs_with_capacity(&self, request: LogRequest, capacity: usize) -> LogStream {
        let span = tracing::info_span!(
            "stream_logs",
            context = %request.context,
            namespace = %request.namespace,
            pod = %request.pod,
            container = ?request.container,
            previous = request.previous,
        );
        let backend = std::sync::Arc::clone(&self.backend);
        LogStream::spawn(
            self.handle(),
            capacity,
            std::sync::Arc::clone(&self.repaint),
            move |sink| backend.stream_logs(request, sink),
            span,
        )
    }
}

/// A one-shot read is a snapshot taken now; the backend does not decide freshness (rule A2).
pub(super) fn stamp_snapshot<T>(result: QueryResult<T>, clock: &dyn Clock) -> QueryResult<T> {
    match result {
        QueryResult::Value(mut snapshot) => {
            snapshot.freshness = Freshness::Snapshot { at: clock.now() };
            QueryResult::Value(snapshot)
        }
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => result,
    }
}
