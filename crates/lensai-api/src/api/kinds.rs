//! The Wave 4 reads: the generic lists, secrets, discovery, custom resources, node metrics and
//! the server version. Each watch returns a [`Watch`], each one-shot read a [`Ticket`].

use super::merge::merge_lists;
use super::reads::stamp_snapshot;
use super::{Api, Ticket, Watch};
use crate::backend::{Repaint, Slot, WatchSink};
use lensai_core::{
    ApiGroupKinds, ContextId, CrdKind, CustomList, KindDetail, KindList, KindRow, NamespaceScope,
    NodeUsage, ObjectRef, QueryResult, ResourceKind, SecretRow,
};
use std::sync::{Arc, Mutex, PoisonError};

/// The scope a kind is watched in: a cluster-scoped kind has no namespace to narrow by, so it is
/// always watched in full (a namespace scope would hide every row of it).
fn scope_for(kind: ResourceKind, scope: NamespaceScope) -> NamespaceScope {
    if kind.is_namespaced() {
        scope
    } else {
        NamespaceScope::All
    }
}

impl Api {
    /// Starts watching one generic list in `scope`. Dropping the [`Watch`] stops it.
    ///
    /// A list with one kind is one backend watch. Roles is two (`RoleBinding` and
    /// `ClusterRoleBinding`), merged here and never in the screen: rows sorted by namespace,
    /// name, then kind; freshness the least fresh of the two; scope `Partial` naming the kind
    /// that is forbidden, failing or still connecting. Cluster-scoped kinds ignore `scope`.
    pub fn watch_kind(
        &self,
        context: &ContextId,
        list: KindList,
        scope: NamespaceScope,
    ) -> Watch<KindRow> {
        match list.kinds() {
            [kind] => {
                let scope = scope_for(*kind, scope);
                let slot = Slot::new();
                let sink = self.sink(&slot);
                let span = tracing::info_span!(
                    "watch", kind = %kind, context = %context, scope = ?scope
                );
                let fut = self
                    .backend
                    .watch_kind(context.clone(), *kind, scope, sink.clone());
                self.spawn_watch(slot, sink, fut, span)
            }
            kinds => self.watch_merged(context, kinds, &scope),
        }
    }

    /// One backend watch per kind, merged into one slot by [`merge_lists`] each time either
    /// reports.
    fn watch_merged(
        &self,
        context: &ContextId,
        kinds: &[ResourceKind],
        scope: &NamespaceScope,
    ) -> Watch<KindRow> {
        let outer = Slot::new();
        let parts: Arc<Vec<(ResourceKind, Arc<Slot<KindRow>>)>> =
            Arc::new(kinds.iter().map(|kind| (*kind, Slot::new())).collect());
        let merge_lock = Arc::new(Mutex::new(()));
        let repaint: Repaint = {
            let (outer, parts, real) = (
                Arc::clone(&outer),
                Arc::clone(&parts),
                Arc::clone(&self.repaint),
            );
            Arc::new(move || {
                let _held = merge_lock.lock().unwrap_or_else(PoisonError::into_inner);
                let latest: Vec<_> = parts.iter().map(|(k, s)| (*k, s.latest())).collect();
                if let Some(merged) = merge_lists(&latest) {
                    outer.replace(merged);
                }
                real();
            })
        };
        let mut tasks = Vec::new();
        for (kind, slot) in parts.iter() {
            let sink = WatchSink::new(
                Arc::clone(slot),
                Arc::clone(&self.clock),
                Arc::clone(&repaint),
            );
            let span = tracing::info_span!(
                "watch", kind = %kind, context = %context, scope = ?scope
            );
            let scope = scope_for(*kind, scope.clone());
            let fut = self
                .backend
                .watch_kind(context.clone(), *kind, scope, sink.clone());
            tasks.extend(self.spawn_watch_task(sink, fut, span));
        }
        Watch { slot: outer, tasks }
    }

    /// Reads one object of a generic list with its detail panel. A snapshot taken when the read
    /// finished (rule A2). A kind with no generic list (pods, secrets, ...) is `Unsupported`.
    pub fn get_kind_detail(&self, target: &ObjectRef) -> Ticket<QueryResult<KindDetail>> {
        let span = tracing::info_span!(
            "get_kind_detail",
            context = %target.context,
            kind = %target.kind,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let read = if KindList::of_kind(target.kind).is_some() {
            Ok(self.backend.get_kind_detail(target))
        } else {
            Err(format!(
                "{} has no generic detail panel; it has its own screen",
                target.kind
            ))
        };
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            match read {
                Ok(read) => stamp_snapshot(read.await, clock.as_ref()),
                Err(reason) => QueryResult::Unsupported { reason },
            }
        })
    }

    /// Starts watching secrets in `scope`: names, types and key sizes, never values (rule D7).
    /// Dropping the [`Watch`] stops it.
    pub fn watch_secrets(&self, context: &ContextId, scope: NamespaceScope) -> Watch<SecretRow> {
        let slot = Slot::new();
        let sink = self.sink(&slot);
        let span =
            tracing::info_span!("watch", kind = "Secret", context = %context, scope = ?scope);
        let fut = self
            .backend
            .watch_secrets(context.clone(), scope, sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }

    /// Reads one secret's metadata (never values). A snapshot taken when the read finished.
    pub fn get_secret(&self, target: &ObjectRef) -> Ticket<QueryResult<SecretRow>> {
        let span = tracing::info_span!(
            "get_secret",
            context = %target.context,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let read = self.backend.get_secret(target);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Discovers the custom resource kinds of `context`, by API group. Run once per context
    /// open. A snapshot taken when the read finished.
    pub fn discover(&self, context: &ContextId) -> Ticket<QueryResult<Vec<ApiGroupKinds>>> {
        let span = tracing::info_span!("discover", context = %context);
        let read = self.backend.discover(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Starts watching the instances of one custom kind. Each report holds exactly one
    /// [`CustomList`]. Dropping the [`Watch`] stops it.
    pub fn watch_custom(
        &self,
        context: &ContextId,
        crd: CrdKind,
        scope: NamespaceScope,
    ) -> Watch<CustomList> {
        let slot = Slot::new();
        let sink = self.sink(&slot);
        let span = tracing::info_span!(
            "watch", kind = %crd.kind, group = %crd.group, context = %context, scope = ?scope
        );
        let fut = self
            .backend
            .watch_custom(context.clone(), crd, scope, sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }

    /// Reads node usage from the metrics API. A snapshot taken when the read finished (rule
    /// A2); a cluster without a metrics server is `Unsupported`, never zero usage. The app
    /// polls this every 15 seconds while the Overview or Nodes screen is shown.
    pub fn node_metrics(&self, context: &ContextId) -> Ticket<QueryResult<Vec<NodeUsage>>> {
        let span = tracing::info_span!("node_metrics", context = %context);
        let read = self.backend.node_metrics(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads the API server's version. A snapshot taken when the read finished.
    pub fn server_version(&self, context: &ContextId) -> Ticket<QueryResult<String>> {
        let span = tracing::info_span!("server_version", context = %context);
        let read = self.backend.server_version(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }
}
