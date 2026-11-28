//! [`ClusterBackend`] over srelens's `srelens-kube` crate (rules C2, C3, G1).
//!
//! Creating the backend contacts no cluster (rule D6): [`ClientCache`] builds a client the first
//! time a watch asks for one. Dropping a watch future drops the srelens watch with it, which
//! closes its connection (rule D4).
//!
//! Reporting rules (A1, A2):
//! - Every srelens update is a full list, reported as [`ResultScope::Complete`].
//! - `WatchStatus::Reconnecting` becomes [`WatchSink::dropped`]. `Live` needs no call: the next
//!   update is reported through [`WatchSink::rows`], which marks the result live again.
//! - If a summary cannot be turned into a row exactly (an unreadable ready count, a negative
//!   restart count, a creation time that is not RFC 3339), the whole update is reported as a
//!   [`QueryErrorKind::Other`] failure naming the object. A row with a guessed value would be a
//!   wrong number on screen, and one missing row would pass for a pod that does not exist. The
//!   next good update replaces the failure.
//! - A watch that ends, with or without an error, never leaves the last value showing as live.

mod actions;
mod classify;
mod contexts;
mod convert;
mod logs;
mod reads;
#[cfg(test)]
mod test_support;
mod watches;

use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::logs::{LogRequest, LogSink};
use lens_core::{
    Action, ActionOutcome, ContextId, ContextInfo, DryRun, EventRow, NamespaceRow, NamespaceScope,
    ObjectRef, PodDetail, PodRow, QueryError, QueryResult,
};
use srelens_kube::client_cache::ClientCache;
use std::path::PathBuf;
use std::sync::Arc;

/// The srelens-backed [`ClusterBackend`].
pub struct SrelensBackend {
    paths: Vec<PathBuf>,
    cache: Arc<ClientCache>,
}

impl SrelensBackend {
    /// Creates a backend over the kubeconfig files `paths`. Reads nothing and contacts no cluster
    /// (rule D6).
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let cache = ClientCache::new_many(paths.clone());
        Self { paths, cache }
    }
}

impl ClusterBackend for SrelensBackend {
    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        contexts::list_contexts(&self.paths)
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        watches::watch_namespaces(Arc::clone(&self.cache), context, sink)
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: NamespaceScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        watches::watch_pods(Arc::clone(&self.cache), context, scope, sink)
    }

    // Wave 2 step 0: the actions and reads below are not wired to srelens yet (Task G). Each
    // answers honestly that it is unsupported or failed, never with a made-up value (rule A1).
    // The action methods fail rather than return a placeholder resource version, because a
    // confirmation bound to a made-up version would be a lie (rule A5).

    fn prepare(
        &self,
        _action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        actions::prepare(target)
    }

    fn execute(
        &self,
        _action: &Action,
        target: &ObjectRef,
        _resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        actions::execute(target)
    }

    fn get_pod(
        &self,
        _context: &ContextId,
        _namespace: &str,
        _name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        reads::get_pod()
    }

    fn get_yaml(&self, _target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        reads::get_yaml()
    }

    fn watch_events(
        &self,
        _context: ContextId,
        _scope: NamespaceScope,
        _involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        reads::watch_events(sink)
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        logs::stream_logs(request, sink)
    }
}
