//! Small builders shared by the fixture backend's trait methods: targets, unknown-context
//! answers and scripted watch replay.

use super::{
    BoxFuture, ContextId, ContextInfo, PathBuf, QueryError, QueryErrorKind, Step, Target, WatchSink,
};

pub(super) fn target(context: &ContextId, namespace: Option<String>, kind: &str) -> Target {
    Target {
        context: context.clone(),
        namespace,
        kind: kind.to_owned(),
        name: None,
    }
}

pub(super) fn unknown_context_error(target: Target) -> QueryError {
    QueryError {
        kind: QueryErrorKind::BadKubeconfig,
        message: format!(
            "no context named {} in the fixture scenarios",
            target.context
        ),
        target,
    }
}

/// A watch the scenario has no script for: unsupported, and silent after that.
pub(super) fn no_script<T: Send + Sync + 'static>(what: &str, sink: WatchSink<T>) -> BoxFuture {
    let reason = format!("the fixture has no script for {what}");
    Box::pin(async move {
        sink.unsupported(reason);
        std::future::pending::<()>().await;
    })
}

pub(super) fn unknown_context<T: Send + Sync + 'static>(
    target: Target,
    sink: WatchSink<T>,
) -> BoxFuture {
    Box::pin(async move {
        sink.failed(unknown_context_error(target));
        std::future::pending::<()>().await;
    })
}

/// Replays `steps` into `sink`, passing delivered rows through `select`, then stays silent.
pub(super) fn run<T: Clone + Send + Sync + 'static>(
    steps: Vec<Step<T>>,
    target: Target,
    sink: WatchSink<T>,
    select: impl Fn(Vec<T>) -> Vec<T> + Send + 'static,
) -> BoxFuture {
    Box::pin(async move {
        for step in steps {
            match step {
                Step::Rows(rows, scope) => sink.rows(select(rows), scope),
                Step::Dropped => sink.dropped(),
                Step::Failed(kind, message) => sink.failed(QueryError {
                    kind,
                    target: target.clone(),
                    message,
                }),
                Step::Unsupported(reason) => sink.unsupported(reason),
                Step::Wait(pause) => tokio::time::sleep(pause).await,
                Step::Until(gate) => gate.opened().await,
                Step::Hang => break,
            }
        }
        // Ending the future would make the Api mark the value stale; a script only drops when
        // it says `Dropped`.
        std::future::pending::<()>().await;
    })
}

/// A fictional kubeconfig context for a scenario.
pub(crate) fn context_info(name: &str, source: &str, is_current: bool) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: format!("https://{name}.example.com:6443"),
        user: format!("{name}-user"),
        namespace: None,
        source: PathBuf::from(source),
        is_current,
    }
}
