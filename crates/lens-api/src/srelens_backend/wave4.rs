//! The Wave 4 backend methods, stubbed: each answers "not wired yet" until task P replaces it
//! (`docs/plans/wave-4.md`). Reads nothing and contacts no cluster, so nothing can be shown as a
//! value that was not read (rule A1).

use crate::actions::target_of;
use crate::backend::{BoxFuture, WatchSink};
use lens_core::{ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult};

/// The reason every stub gives.
pub(super) const NOT_WIRED: &str = "not wired yet";

/// A watch that reports `Unsupported` and ends.
pub(super) fn watch<T: Send + Sync + 'static>(
    context: &ContextId,
    what: &str,
    sink: &WatchSink<T>,
) -> BoxFuture {
    tracing::debug!(context = %context, what, "wave 4 watch is not wired yet");
    sink.unsupported(NOT_WIRED);
    // Ending the future is fine: `Api` then marks a live value stale, and there is none.
    Box::pin(async {})
}

/// A one-shot read that answers `Unsupported`.
pub(super) fn read<T: Send + 'static>(what: &str) -> BoxFuture<QueryResult<T>> {
    tracing::debug!(what, "wave 4 read is not wired yet");
    Box::pin(async {
        QueryResult::Unsupported {
            reason: NOT_WIRED.to_owned(),
        }
    })
}

/// A reveal step that fails as "not wired yet": nothing was read.
pub(super) fn refuse<T: Send + 'static>(target: &ObjectRef) -> BoxFuture<Result<T, QueryError>> {
    let error = QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: format!("revealing secrets is {NOT_WIRED}; nothing was read"),
    };
    Box::pin(async move { Err(error) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lens_core::ResourceKind;

    #[tokio::test]
    async fn a_stubbed_read_is_unsupported_not_empty() {
        // provenance: derived from the spec (docs/plans/wave-4.md, "Fixtures and stubs"): every
        // new srelens method returns Unsupported { reason: "not wired yet" } until task P.
        let result: QueryResult<String> = read("server version").await;
        assert_eq!(
            result,
            QueryResult::Unsupported {
                reason: "not wired yet".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn a_stubbed_reveal_step_fails_without_a_value() {
        // provenance: derived from rule D7 and the spec: a reveal that is not wired reads
        // nothing and says so.
        let target = ObjectRef {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: ResourceKind::Secret,
            name: "db".to_owned(),
        };
        let Err(error) = refuse::<()>(&target).await else {
            panic!("a stub must not succeed");
        };
        assert_eq!(error.kind, QueryErrorKind::Other);
        assert!(error.message.contains("not wired yet"));
    }
}
