//! The live suite: kubecortex-api's public `Api` against a real kind cluster built by `e2e/run.sh`.
//! Expected values are derived from `e2e/scenario/*` and the Kubernetes and Helm documentation,
//! and each test says so. Where the real cluster contradicts what kubecortex-api assumes, the test
//! states the derived expectation and fails; it is never bent to pass.

mod actions;
mod apply;
mod contexts;
mod delivery;
mod esync;
mod forward;
mod helm;
mod net;
mod scaling;
mod secrets;
mod terminals;
mod workloads;

use kubecortex_core::PodRow;

/// The pod whose name starts with `prefix` (deployment pods carry a generated suffix).
pub fn pod_with_prefix<'a>(rows: &'a [PodRow], prefix: &str) -> Option<&'a PodRow> {
    rows.iter().find(|row| row.name.starts_with(prefix))
}
