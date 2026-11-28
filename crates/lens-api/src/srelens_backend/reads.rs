//! One-shot reads and the events watch. Not wired to srelens yet (Task G).

use crate::backend::{BoxFuture, WatchSink};
use lens_core::{EventRow, PodDetail, QueryResult};

pub(super) const NOT_WIRED_READ: &str = "this read is not wired to srelens in this build yet";

pub(super) fn get_pod() -> BoxFuture<QueryResult<PodDetail>> {
    Box::pin(async {
        QueryResult::Unsupported {
            reason: NOT_WIRED_READ.to_owned(),
        }
    })
}

pub(super) fn get_yaml() -> BoxFuture<QueryResult<String>> {
    Box::pin(async {
        QueryResult::Unsupported {
            reason: NOT_WIRED_READ.to_owned(),
        }
    })
}

pub(super) fn watch_events(sink: WatchSink<EventRow>) -> BoxFuture {
    Box::pin(async move {
        sink.unsupported(NOT_WIRED_READ);
    })
}
