//! Actions on objects. Not wired to srelens yet (Task G).

use crate::actions::target_of;
use crate::backend::BoxFuture;
use lens_core::{ActionOutcome, DryRun, ObjectRef, QueryError, QueryErrorKind};

pub(super) fn prepare(target: &ObjectRef) -> BoxFuture<Result<(String, DryRun), QueryError>> {
    let error = not_wired_error(target);
    Box::pin(async move { Err(error) })
}

pub(super) fn execute(target: &ObjectRef) -> BoxFuture<ActionOutcome> {
    let error = not_wired_error(target);
    Box::pin(async move { ActionOutcome::Failed(error) })
}

fn not_wired_error(target: &ObjectRef) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: "actions are not wired to srelens in this build yet".to_owned(),
    }
}
