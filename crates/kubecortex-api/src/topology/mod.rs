//! The topology engine (Wave 6, task H3): inputs to graph to layout, pure and tested without a
//! cluster. The painter in `kubecortex-app` draws the result and decides nothing (rule C5).
//!
//! - [`build_graph`]: nodes, edges that say why they exist, tones, the 150-node cap and a
//!   placeholder for every kind that could not be read.
//! - [`layout`]: integer layers and rows, deterministic and iterative.
//! - [`topology_view`]: the two together, and the states that are not a graph (rule A1).

mod cap;
mod env;
mod graph;
mod layout;
mod merge;
mod tone;

#[cfg(test)]
mod tests_graph;
#[cfg(test)]
mod tests_layout;
#[cfg(test)]
mod tests_view;

pub use graph::build_graph;
pub use layout::layout;

pub(crate) use env::host_of_env;
pub(crate) use merge::{Merged, Parts, SliceRow, merge_parts};

use kubecortex_core::{
    NamespaceScope, TopologyInputs, TopologyNode, TopologyOutcome, TopologyView,
};

/// The workload kinds, as `MissingKind::kind` names them.
pub(crate) const WORKLOAD_KINDS: [&str; 3] = ["Deployment", "StatefulSet", "DaemonSet"];

/// The order nodes are kept and laid out in: kind rank, namespace, name, port, then id.
pub(crate) fn sort_key(node: &TopologyNode) -> (u8, &str, &str, Option<u16>, &str) {
    (
        node.kind.rank(),
        node.namespace.as_deref().unwrap_or_default(),
        node.name.as_str(),
        node.port,
        node.id.0.as_str(),
    )
}

/// Builds the graph and its layout from the merged inputs, or the state to draw instead.
///
/// The states are distinct (rule A1), decided here and never by the screen:
///
/// - a watch that has not answered ([`TopologyInputs::pending`]): [`TopologyOutcome::Connecting`],
///   before anything else, so a kind not yet listed is never "no workloads" or "no access";
/// - every workload kind unreadable: [`TopologyOutcome::NoAccess`], never "no workloads";
/// - no workload in scope and every kind listed: [`TopologyOutcome::NoWorkloads`];
/// - otherwise a [`TopologyOutcome::View`]. A kind that could not be read has a dashed
///   placeholder and is named in `graph.missing`; objects the cap hid are in `graph.cap`.
pub fn topology_view(inputs: &TopologyInputs, scope: &NamespaceScope) -> TopologyOutcome {
    if !inputs.pending.is_empty() {
        return TopologyOutcome::Connecting {
            waiting: inputs.pending.clone(),
        };
    }
    let unreadable = |kind: &str| inputs.missing.iter().any(|m| m.kind == kind);
    // Workloads beside an unreadable kind come from another namespace of several.
    if inputs.workloads.is_empty() && WORKLOAD_KINDS.iter().all(|kind| unreadable(kind)) {
        return TopologyOutcome::NoAccess {
            kinds: inputs.missing.clone(),
        };
    }
    let has_workload = inputs
        .workloads
        .iter()
        .any(|w| graph::in_scope(scope, &w.namespace));
    if !has_workload && inputs.missing.is_empty() {
        return TopologyOutcome::NoWorkloads;
    }
    let graph = build_graph(inputs, scope);
    let layout = layout(&graph);
    TopologyOutcome::View(TopologyView { graph, layout })
}
