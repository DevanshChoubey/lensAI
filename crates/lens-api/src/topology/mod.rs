//! The topology engine's surface (Wave 6). Step 0 freezes the signature; task H3 owns the
//! computation (edges, tones, the cap and the layered layout) in this directory.

use lens_core::{NamespaceScope, TopologyInputs, TopologyOutcome};

/// Builds the graph and its layout from the merged inputs: the graph (nodes, edges with the reason
/// each exists, tones, the 150-node cap) and the layered layout, in integers (rule A8).
///
/// Step 0 answers `Unsupported` for every input, never an empty graph: an empty graph would
/// read as "no workloads" (rule A1). Task H3 replaces the body and keeps the signature.
pub fn topology_view(_inputs: &TopologyInputs, _scope: &NamespaceScope) -> TopologyOutcome {
    TopologyOutcome::Unsupported {
        reason: "the topology engine is not built yet (Wave 6 task H3)".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_zero_never_answers_with_an_empty_graph() {
        // provenance: derived from rule A1 and the plan: until task H3 lands the engine says
        // Unsupported; an empty view would pass for "no workloads in scope".
        let outcome = topology_view(&TopologyInputs::default(), &NamespaceScope::All);
        assert!(matches!(outcome, TopologyOutcome::Unsupported { .. }));
    }
}
