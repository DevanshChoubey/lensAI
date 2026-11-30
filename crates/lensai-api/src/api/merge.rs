//! Merging the lists of one generic list that is more than one watch (Roles: `RoleBinding` and
//! `ClusterRoleBinding`). Pure: same inputs, same output (rule A7).

use lensai_core::{
    Freshness, KindRow, QueryError, QueryResult, ResourceKind, ResultScope, Snapshot,
};
use std::sync::Arc;

/// One part's latest result, `None` while its first report has not arrived.
pub(super) type Part = (ResourceKind, Option<Arc<QueryResult<Vec<KindRow>>>>);

/// The merged result of `parts`, or `None` while there is nothing to show yet.
///
/// - Rows of every readable part, sorted by (namespace, name, kind); a missing namespace sorts
///   first. The sort is stable.
/// - Freshness is the least fresh of the readable parts (rule A2).
/// - Scope is `Partial` when any part is forbidden, failing, unsupported or still connecting,
///   or itself partial, naming each as `Kind: what` (rule A1).
/// - Nothing readable: `None` while any part still connects (a part that has answered with a
///   failure does not turn a loading list into an error), otherwise the error of the first
///   failing part with every part named in its message, or `Unsupported` when none failed.
pub(super) fn merge_lists(parts: &[Part]) -> Option<QueryResult<Vec<KindRow>>> {
    let mut rows: Vec<KindRow> = Vec::new();
    let mut freshness: Option<Freshness> = None;
    let mut missing: Vec<String> = Vec::new();
    let mut failures: Vec<(ResourceKind, &QueryError)> = Vec::new();
    let mut unsupported: Vec<(ResourceKind, &str)> = Vec::new();
    let mut connecting: Vec<ResourceKind> = Vec::new();
    for (kind, held) in parts {
        let Some(result) = held else {
            connecting.push(*kind);
            continue;
        };
        match result.as_ref() {
            QueryResult::Value(snapshot) => {
                rows.extend(snapshot.value.iter().cloned());
                freshness = Some(
                    freshness.map_or(snapshot.freshness, |f| f.least_fresh(snapshot.freshness)),
                );
                if let ResultScope::Partial { missing: m } = &snapshot.scope {
                    missing.extend(m.iter().map(|what| format!("{kind}: {what}")));
                }
            }
            QueryResult::Unsupported { reason } => unsupported.push((*kind, reason)),
            QueryResult::Error(error) => failures.push((*kind, error)),
        }
    }
    let Some(freshness) = freshness else {
        return nothing_readable(&failures, &unsupported, &connecting);
    };
    missing.extend(connecting.iter().map(|k| format!("{k}: still connecting")));
    missing.extend(
        unsupported
            .iter()
            .map(|(k, r)| format!("{k}: not supported: {r}")),
    );
    missing.extend(failures.iter().map(|(k, e)| format!("{k}: {}", e.kind)));
    missing.sort();
    missing.dedup();
    rows.sort_by(|a, b| (&a.namespace, &a.name, a.kind).cmp(&(&b.namespace, &b.name, b.kind)));
    let scope = if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    };
    Some(QueryResult::Value(Snapshot {
        value: rows,
        freshness,
        scope,
    }))
}

/// The result when no part gave rows.
fn nothing_readable(
    failures: &[(ResourceKind, &QueryError)],
    unsupported: &[(ResourceKind, &str)],
    connecting: &[ResourceKind],
) -> Option<QueryResult<Vec<KindRow>>> {
    if !connecting.is_empty() {
        return None;
    }
    let mut named: Vec<String> = failures
        .iter()
        .map(|(k, e)| format!("{k}: {}", e.message))
        .collect();
    named.extend(
        unsupported
            .iter()
            .map(|(k, r)| format!("{k}: not supported: {r}")),
    );
    let message = named.join("; ");
    Some(match failures.first() {
        Some((_, first)) => QueryResult::Error(QueryError {
            kind: first.kind,
            target: first.target.clone(),
            message,
        }),
        None => QueryResult::Unsupported { reason: message },
    })
}
