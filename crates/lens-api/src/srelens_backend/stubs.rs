//! What a watch reports while its kind is not wired to srelens yet. The Wave 3 srelens task
//! replaces each caller; until then the screen shows an honest "unsupported", never an empty
//! list (rule A1).

use crate::backend::{BoxFuture, WatchSink};

/// Reports `unsupported` once, then stays open and silent like a connected watch.
pub(super) fn not_wired<T: Send + Sync + 'static>(
    what: &'static str,
    sink: WatchSink<T>,
) -> BoxFuture {
    Box::pin(async move {
        sink.unsupported(format!(
            "watching {what} is not wired in this build yet, so nothing is shown for it"
        ));
        std::future::pending::<()>().await;
    })
}
