//! Several namespaces at once (Wave 23). The API server lists every namespace or one, so a scope
//! of several is one request per namespace, merged here and never in a screen (rule C5).
//!
//! A watch of several namespaces holds one task per namespace; dropping it stops them all (rule
//! D4). [`merge_namespaces`] is pure: same answers, same result (rule A7).

use super::several_rows::JoinNamespaces;
use super::{Api, Ticket, Watch, reads::stamp_snapshot};
use crate::backend::{BoxFuture, Repaint, Slot, WatchSink};
use kubecortex_core::{
    Freshness, NamespacePart, NamespaceScope, PartState, QueryError, QueryErrorKind, QueryResult,
    ReadScope, ResultScope, Snapshot, Target,
};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::task::JoinHandle;

/// One namespace and its latest answer, `None` while there is none.
pub(super) type Answer<V> = (String, Option<Arc<QueryResult<V>>>);

/// What [`merge_namespaces`] gathers.
struct Gathered<V> {
    values: Vec<V>,
    freshness: Option<Freshness>,
    parts: Vec<NamespacePart>,
    /// The target of the first failure, for an error that covers them all.
    target: Option<Target>,
}

/// The merged result of `answers`, or `None` while there is nothing to show yet.
///
/// - The rows of every namespace that answered, joined in the list's own order; freshness is the
///   least fresh of them (rule A2).
/// - Scope `Complete` only when every namespace answered in full and they are all live or none
///   is. Otherwise [`ResultScope::Namespaces`], which says what each one is (rule A1).
/// - No namespace gave rows: `None` while any still connects, otherwise an error (`Forbidden` only
///   when every one refused) or `Unsupported`.
pub(super) fn merge_namespaces<V: JoinNamespaces>(answers: &[Answer<V>]) -> Option<QueryResult<V>> {
    let mut seen = Gathered {
        values: Vec::new(),
        freshness: None,
        parts: Vec::new(),
        target: None,
    };
    for (namespace, held) in answers {
        let state = take(&mut seen, held.as_deref());
        seen.parts.push(NamespacePart {
            namespace: namespace.clone(),
            state,
        });
    }
    let Some(freshness) = seen.freshness else {
        return nothing_read(seen.parts, seen.target);
    };
    let scope = if settled(&seen.parts) {
        ResultScope::Complete
    } else {
        ResultScope::Namespaces { parts: seen.parts }
    };
    Some(QueryResult::Value(Snapshot {
        value: V::join(seen.values),
        freshness,
        scope,
    }))
}

/// Keeps one namespace's rows, when it has any to give, and says what it is.
fn take<V: JoinNamespaces>(seen: &mut Gathered<V>, held: Option<&QueryResult<V>>) -> PartState {
    let Some(result) = held else {
        return PartState::Connecting;
    };
    match result {
        QueryResult::Value(snapshot) => {
            if let Some(state) = snapshot.value.not_read() {
                return state;
            }
            seen.values.push(snapshot.value.clone());
            seen.freshness = Some(
                seen.freshness
                    .map_or(snapshot.freshness, |f| f.least_fresh(snapshot.freshness)),
            );
            let mut missing = snapshot.scope.missing().unwrap_or_default();
            if missing.is_empty() && snapshot.scope.is_partial() {
                missing.push("part of it".to_owned());
            }
            PartState::Answered {
                freshness: snapshot.freshness,
                missing,
            }
        }
        QueryResult::Unsupported { reason } => PartState::Unsupported {
            reason: reason.clone(),
        },
        QueryResult::Error(error) => {
            seen.target.get_or_insert_with(|| error.target.clone());
            PartState::Failed {
                kind: error.kind,
                message: error.message.clone(),
            }
        }
    }
}

/// Whether the parts need no words of their own: all answered in full, all live or none.
fn settled(parts: &[NamespacePart]) -> bool {
    let live: Option<Vec<bool>> = parts
        .iter()
        .map(|part| match &part.state {
            PartState::Answered { freshness, missing } => {
                missing.is_empty().then(|| freshness.is_live())
            }
            PartState::Connecting | PartState::Failed { .. } | PartState::Unsupported { .. } => {
                None
            }
        })
        .collect();
    live.is_some_and(|live| live.iter().all(|l| *l) || live.iter().all(|l| !l))
}

/// The result when no namespace gave rows.
fn nothing_read<V>(parts: Vec<NamespacePart>, target: Option<Target>) -> Option<QueryResult<V>> {
    let mut named = Vec::new();
    let mut kinds = Vec::new();
    let mut reasons = Vec::new();
    for part in parts {
        let ns = part.namespace;
        match part.state {
            PartState::Connecting => return None,
            PartState::Answered { .. } => {}
            PartState::Failed { kind, message } => {
                named.push(format!("{ns}: {message}"));
                kinds.push(kind);
            }
            PartState::Unsupported { reason } => {
                named.push(format!("{ns}: not supported: {reason}"));
                reasons.push(reason);
            }
        }
    }
    let Some(first) = kinds.first().copied() else {
        reasons.dedup();
        let reason = reasons.join("; ");
        return Some(QueryResult::Unsupported { reason });
    };
    let other = kinds
        .iter()
        .copied()
        .find(|k| *k != QueryErrorKind::Forbidden);
    let kind = match (other, reasons.is_empty()) {
        (Some(other), _) => other,
        (None, true) => first,
        // Some refused and some are not handled: neither word covers both.
        (None, false) => QueryErrorKind::Other,
    };
    let target = target.map_or_else(
        || Target {
            context: kubecortex_core::ContextId(String::new()),
            namespace: None,
            kind: "List".to_owned(),
            name: None,
        },
        |t| Target {
            namespace: None,
            ..t
        },
    );
    Some(QueryResult::Error(QueryError {
        kind,
        target,
        message: named.join("; "),
    }))
}

impl Api {
    /// Watches `scope` with one backend watch per request it needs, merged into one result.
    /// Dropping the [`Watch`] stops all of them.
    pub(super) fn watch_scope<T>(
        &self,
        scope: NamespaceScope,
        span: &tracing::Span,
        start: impl Fn(ReadScope, WatchSink<T>) -> BoxFuture,
    ) -> Watch<T>
    where
        T: Clone + Send + Sync + 'static,
        Vec<T>: JoinNamespaces,
    {
        let slot = Slot::new();
        let tasks = self.watch_scope_into(&slot, &self.repaint, (scope, span), start);
        Watch { slot, tasks }
    }

    /// [`Api::watch_scope`] into a slot and repaint of the caller's, for a list that is itself one
    /// part of a merge (Roles).
    pub(super) fn watch_scope_into<T>(
        &self,
        outer: &Arc<Slot<T>>,
        repaint: &Repaint,
        (scope, span): (NamespaceScope, &tracing::Span),
        start: impl Fn(ReadScope, WatchSink<T>) -> BoxFuture,
    ) -> Vec<JoinHandle<()>>
    where
        T: Clone + Send + Sync + 'static,
        Vec<T>: JoinNamespaces,
    {
        let begin = |slot: &Arc<Slot<T>>, repaint: &Repaint, read: ReadScope| {
            let sink = WatchSink::new(
                Arc::clone(slot),
                Arc::clone(&self.clock),
                Arc::clone(repaint),
            );
            let fut = start(read, sink.clone());
            self.spawn_watch_task(sink, fut, span.clone())
        };
        let names = match scope {
            NamespaceScope::All => {
                return begin(outer, repaint, ReadScope::All).into_iter().collect();
            }
            NamespaceScope::One(name) => {
                return begin(outer, repaint, ReadScope::One(name))
                    .into_iter()
                    .collect();
            }
            NamespaceScope::Several(set) => Vec::from(set),
        };
        let parts: Arc<Vec<(String, Arc<Slot<T>>)>> =
            Arc::new(names.into_iter().map(|n| (n, Slot::new())).collect());
        let merge_lock = Arc::new(Mutex::new(()));
        let merged: Repaint = {
            let (outer, parts, real) = (Arc::clone(outer), Arc::clone(&parts), Arc::clone(repaint));
            Arc::new(move || {
                {
                    let _held = merge_lock.lock().unwrap_or_else(PoisonError::into_inner);
                    let latest: Vec<_> =
                        parts.iter().map(|(n, s)| (n.clone(), s.latest())).collect();
                    if let Some(result) = merge_namespaces(&latest) {
                        outer.replace(result);
                    }
                }
                real();
            })
        };
        parts
            .iter()
            .filter_map(|(name, slot)| begin(slot, &merged, ReadScope::One(name.clone())))
            .collect()
    }

    /// Reads `scope` once: one read per request it needs, at the same time, merged into one
    /// answer. A snapshot taken when the last of them finished (rule A2).
    pub(super) fn read_scope<V: JoinNamespaces>(
        &self,
        span: tracing::Span,
        scope: NamespaceScope,
        read: impl Fn(ReadScope) -> BoxFuture<QueryResult<V>>,
    ) -> Ticket<QueryResult<V>> {
        let clock = Arc::clone(&self.clock);
        let reads = read_each(scope, read);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(reads.await, clock.as_ref()) },
        )
    }
}

/// The scope a kind is read in: a cluster-scoped kind has no namespace to narrow by, so it is read
/// in full and once (a namespace scope would hide every row of it, several would repeat them).
pub(super) fn namespaces_of(namespaced: bool, scope: NamespaceScope) -> NamespaceScope {
    if namespaced {
        scope
    } else {
        NamespaceScope::All
    }
}

/// The merged answer of one read per request `scope` needs, at the same time.
pub(super) fn read_each<V: JoinNamespaces>(
    scope: NamespaceScope,
    read: impl Fn(ReadScope) -> BoxFuture<QueryResult<V>>,
) -> BoxFuture<QueryResult<V>> {
    let names = match scope {
        NamespaceScope::All => return read(ReadScope::All),
        NamespaceScope::One(name) => return read(ReadScope::One(name)),
        NamespaceScope::Several(set) => Vec::from(set),
    };
    let reads: Vec<_> = names
        .into_iter()
        .map(|name| {
            let fut = read(ReadScope::One(name.clone()));
            async move { (name, Some(Arc::new(fut.await))) }
        })
        .collect();
    Box::pin(async move {
        let answers = futures::future::join_all(reads).await;
        merge_namespaces(&answers).unwrap_or_else(|| QueryResult::Unsupported {
            reason: "a namespace did not answer".to_owned(),
        })
    })
}
