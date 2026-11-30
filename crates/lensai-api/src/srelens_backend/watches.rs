//! The namespace and pod watches, and how a watch's progress is reported (rules A1, A2, D4).

use super::classify::query_error;
use super::convert::{RowError, namespace_rows, pod_rows};
use crate::backend::{BoxFuture, WatchSink};
use lensai_core::{
    ContextId, NamespaceRow, NamespaceScope, PodRow, QueryError, QueryErrorKind, ResultScope,
    Target,
};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::watch::{
    NamespaceSummary, WatchStatus, watch_namespaces as srelens_watch_namespaces,
    watch_pods as srelens_watch_pods,
};
use srelens_kube::workloads::PodSummary;
use std::sync::Arc;

pub(super) fn watch_namespaces(
    cache: Arc<ClientCache>,
    context: ContextId,
    sink: WatchSink<NamespaceRow>,
) -> BoxFuture {
    let target = Target {
        context: context.clone(),
        namespace: None,
        kind: "Namespace".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let update_sink = sink.clone();
        let update_target = target.clone();
        let status_sink = sink.clone();
        let outcome = srelens_watch_namespaces(
            cache,
            context.0,
            String::new(),
            move |summaries: Vec<NamespaceSummary>| match namespace_rows(&summaries) {
                Ok(rows) => update_sink.rows(rows, ResultScope::Complete),
                Err(e) => update_sink.failed(row_failure(&update_target, &e)),
            },
            move |status| report_status(status, &status_sink),
        )
        .await;
        finish(outcome, &target, &sink);
    })
}

pub(super) fn watch_pods(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: NamespaceScope,
    sink: WatchSink<PodRow>,
) -> BoxFuture {
    let (namespace, target_namespace) = match scope {
        NamespaceScope::All => (String::new(), None),
        NamespaceScope::One(ns) => (ns.clone(), Some(ns)),
    };
    let target = Target {
        context: context.clone(),
        namespace: target_namespace,
        kind: "Pod".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let update_sink = sink.clone();
        let update_target = target.clone();
        let status_sink = sink.clone();
        let outcome = srelens_watch_pods(
            cache,
            context.0,
            namespace,
            move |summaries: Vec<PodSummary>| match pod_rows(&summaries) {
                Ok(rows) => update_sink.rows(rows, ResultScope::Complete),
                Err(e) => update_sink.failed(row_failure(&update_target, &e)),
            },
            move |status| report_status(status, &status_sink),
        )
        .await;
        finish(outcome, &target, &sink);
    })
}

/// Maps srelens's connection state to the sink (rule A2). `Live` is not reported: the next
/// update marks the result live.
pub(super) fn report_status<T: Clone>(status: WatchStatus, sink: &WatchSink<T>) {
    match status {
        WatchStatus::Reconnecting => sink.dropped(),
        WatchStatus::Live => {}
    }
}

/// Reports how a watch ended. Either way the last value stops showing as live (rule A2).
pub(super) fn finish<T: Clone>(outcome: Result<(), String>, target: &Target, sink: &WatchSink<T>) {
    match outcome {
        Ok(()) => sink.dropped(),
        Err(message) => sink.failed(query_error(target, &message)),
    }
}

pub(super) fn row_failure(target: &Target, error: &RowError) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: format!("a {error}; the list is not shown rather than shown wrong"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::SrelensBackend;
    use super::super::test_support::{KUBECONFIG, scratch, sink, write_kubeconfig};
    use super::*;
    use crate::backend::ClusterBackend;
    use lensai_core::{ContextId, Freshness, QueryResult};

    #[test]
    fn status_reconnecting_turns_a_live_list_stale() {
        // provenance: derived from rule A2 and the sink's contract.
        let (sink, slot) = sink::<PodRow>();
        sink.rows(Vec::new(), ResultScope::Complete);
        report_status(WatchStatus::Live, &sink);
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Value(s)) if s.freshness == Freshness::Live
        ));
        report_status(WatchStatus::Reconnecting, &sink);
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Value(s)) if matches!(s.freshness, Freshness::Stale { .. })
        ));
    }

    #[tokio::test]
    async fn an_unknown_context_reports_a_typed_failure_without_network() {
        // provenance: derived from srelens connect.rs: an unknown context yields the string
        // "context '<name>' not found in kubeconfig" before any connection is attempted.
        let dir = scratch("watch");
        let path = write_kubeconfig(&dir, "config", KUBECONFIG);
        let backend = SrelensBackend::new(vec![path]);
        let (sink, slot) = sink::<PodRow>();
        backend
            .watch_pods(
                ContextId("no-such".to_owned()),
                NamespaceScope::One("shop".to_owned()),
                sink,
            )
            .await;
        std::fs::remove_dir_all(&dir).ok();
        match slot.latest().as_deref() {
            Some(QueryResult::Error(e)) => {
                assert_eq!(e.kind, QueryErrorKind::BadKubeconfig, "{e}");
                assert_eq!(e.target.kind, "Pod");
                assert_eq!(e.target.namespace.as_deref(), Some("shop"));
                assert_eq!(e.target.context, ContextId("no-such".to_owned()));
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }
}
