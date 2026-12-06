//! Row builders the fixture data and tests share.

use super::fixture_epoch;
use kubecortex_core::{NamespacePhase, NamespaceRow, PodPhase, PodRow, ReadyCount};
use std::time::Duration;

/// An Active namespace created `age` before [`fixture_epoch`].
pub(crate) fn namespace(name: &str, age: Duration) -> NamespaceRow {
    NamespaceRow {
        name: name.to_owned(),
        phase: NamespacePhase::Active,
        created: fixture_epoch().checked_sub(age),
    }
}

/// A pod as `kubectl get pods` would list it: `status` is the STATUS word, `ready` is
/// ready/total containers.
pub(crate) fn pod(
    namespace: &str,
    name: &str,
    status: &str,
    ready: (u32, u32),
    restarts: u32,
    node: Option<&str>,
    age: Duration,
) -> PodRow {
    let phase = match status {
        "Running" | "CrashLoopBackOff" => PodPhase::Running,
        "Pending" | "ImagePullBackOff" => PodPhase::Pending,
        "Completed" => PodPhase::Succeeded,
        other => PodPhase::Other(other.to_owned()),
    };
    PodRow {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        phase,
        status: status.to_owned(),
        ready: ReadyCount {
            ready: ready.0,
            total: ready.1,
        },
        restarts,
        node: node.map(str::to_owned),
        created: fixture_epoch().checked_sub(age),
    }
}
