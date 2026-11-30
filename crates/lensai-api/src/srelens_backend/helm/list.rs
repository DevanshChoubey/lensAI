//! The release list: one cluster-wide read, or, when that is forbidden, one read per namespace
//! (rule A1: forbidden, partial, empty and failed are different results).

use super::assemble::Gathered;
use super::pods::Named;
use crate::srelens_backend::reads::read_scoped;
use futures::StreamExt as _;
use lensai_core::{
    ContextId, NamespaceScope, QueryError, QueryErrorKind, QueryResult, ReleaseList, ResultScope,
    Target,
};
use std::future::Future;

/// Namespaces read at once in the fallback.
const FALLBACK_PARALLEL: usize = 8;

/// What one read of a namespace (or the whole cluster) gave: what it found, and whether the
/// page cap stopped it early.
pub(super) type Read = Result<(Gathered, bool), QueryError>;

fn target(context: &ContextId, namespace: Option<&str>) -> Target {
    Target {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind: "Secret".to_owned(),
        name: None,
    }
}

fn capped_note(namespace: Option<&str>) -> String {
    match namespace {
        Some(ns) => format!("Helm Secrets in {ns} beyond the first 100000"),
        None => "Helm Secrets beyond the first 100000".to_owned(),
    }
}

/// An answer, and the workloads of each release (for the "pods failing" join).
pub(super) type Listed = (QueryResult<ReleaseList>, Named);

fn value(gathered: Gathered, missing: Vec<String>) -> Listed {
    let mut missing = missing;
    missing.sort();
    let scope = if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    };
    let (list, named) = gathered.into_list_named();
    (read_scoped(list, scope), named)
}

/// Reads `scope`. `list_in(None)` reads the whole cluster, `list_in(Some(ns))` one namespace and
/// `namespaces()` names every namespace, for the fallback.
#[cfg(test)]
pub(super) async fn list_scoped<L, LF, N, NF>(
    context: &ContextId,
    scope: NamespaceScope,
    list_in: L,
    namespaces: N,
) -> QueryResult<ReleaseList>
where
    L: Fn(Option<String>) -> LF,
    LF: Future<Output = Read>,
    N: Fn() -> NF,
    NF: Future<Output = Result<Vec<String>, QueryError>>,
{
    list_scoped_named(context, scope, list_in, namespaces)
        .await
        .0
}

/// [`list_scoped`] with the workloads each release names.
pub(super) async fn list_scoped_named<L, LF, N, NF>(
    context: &ContextId,
    scope: NamespaceScope,
    list_in: L,
    namespaces: N,
) -> Listed
where
    L: Fn(Option<String>) -> LF,
    LF: Future<Output = Read>,
    N: Fn() -> NF,
    NF: Future<Output = Result<Vec<String>, QueryError>>,
{
    let one = match &scope {
        NamespaceScope::One(ns) => Some(ns.clone()),
        NamespaceScope::All => None,
    };
    match list_in(one.clone()).await {
        Ok((gathered, capped)) => {
            let missing = if capped {
                vec![capped_note(one.as_deref())]
            } else {
                Vec::new()
            };
            value(gathered, missing)
        }
        Err(error) if one.is_none() && error.kind == QueryErrorKind::Forbidden => {
            fallback(context, &list_in, &namespaces).await
        }
        Err(error) => (QueryResult::Error(error), Named::new()),
    }
}

async fn fallback<L, LF, N, NF>(context: &ContextId, list_in: &L, namespaces: &N) -> Listed
where
    L: Fn(Option<String>) -> LF,
    LF: Future<Output = Read>,
    N: Fn() -> NF,
    NF: Future<Output = Result<Vec<String>, QueryError>>,
{
    let names = match namespaces().await {
        Ok(names) => names,
        Err(error) if error.kind == QueryErrorKind::Forbidden => {
            return (
                QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Forbidden,
                    target: target(context, None),
                    message: "Secrets cannot be listed across the cluster and namespaces cannot \
                              be listed, so there is no namespace to try. Choose a namespace."
                        .to_owned(),
                }),
                Named::new(),
            );
        }
        Err(error) => return (QueryResult::Error(error), Named::new()),
    };
    let reads: Vec<(String, Read)> = futures::stream::iter(names)
        .map(|ns| async move {
            let read = list_in(Some(ns.clone())).await;
            (ns, read)
        })
        .buffer_unordered(FALLBACK_PARALLEL)
        .collect()
        .await;
    merge_reads(context, reads)
}

/// Joins the per-namespace reads. A forbidden namespace is named as it is; one that failed
/// another way is named with that failure's kind, never as "forbidden".
fn merge_reads(context: &ContextId, reads: Vec<(String, Read)>) -> Listed {
    let mut all = Gathered::default();
    let mut missing = Vec::new();
    let mut readable = 0_usize;
    let mut first_failure: Option<QueryError> = None;
    for (ns, read) in reads {
        match read {
            Ok((gathered, capped)) => {
                readable += 1;
                all.merge(gathered);
                if capped {
                    missing.push(capped_note(Some(&ns)));
                }
            }
            Err(error) if error.kind == QueryErrorKind::Forbidden => missing.push(ns),
            Err(error) => {
                missing.push(format!("{ns} (not read: {})", error.kind));
                if first_failure.is_none() {
                    first_failure = Some(error);
                }
            }
        }
    }
    if readable == 0 && !missing.is_empty() {
        let error = first_failure.unwrap_or_else(|| QueryError {
            kind: QueryErrorKind::Forbidden,
            target: target(context, None),
            message: "Secrets cannot be listed in any namespace".to_owned(),
        });
        return (QueryResult::Error(error), Named::new());
    }
    value(all, missing)
}
