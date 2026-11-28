//! The log stream. Not wired to srelens yet (Task G).

use super::reads::NOT_WIRED_READ;
use crate::backend::BoxFuture;
use crate::logs::{LogRequest, LogSink};
use lens_core::{QueryError, QueryErrorKind, StreamState, Target};

pub(super) fn stream_logs(request: LogRequest, sink: LogSink) -> BoxFuture {
    let target = Target {
        context: request.context,
        namespace: Some(request.namespace),
        kind: "Pod".to_owned(),
        name: Some(request.pod),
    };
    Box::pin(async move {
        sink.state(StreamState::Failed(QueryError {
            kind: QueryErrorKind::Other,
            target,
            message: NOT_WIRED_READ.to_owned(),
        }));
    })
}
