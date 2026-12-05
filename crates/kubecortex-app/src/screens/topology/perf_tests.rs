//! Frame cost of the Topology screen on a large cluster (the owner's froze at 277 objects).
//!
//! provenance: derived. The budget is the responsiveness target: a frame the user waits on must
//! stay under 100 ms (the 100 ms "instant" threshold; 60 fps would be 16 ms, but a software test
//! harness without a GPU is allowed six times that). The graph is synthetic and hand-laid: 20
//! Ingresses (layer 0), 100 Services (layer 1) and 157 workloads (layer 2) are 277 nodes, each
//! Service has one Ingress or none and one workload, so 100 + 100 = 200 edges.

use super::{State, preview};
use crate::test_support::ready;
use crate::theme::Theme;
use egui::vec2;
use egui_kittest::Harness;
use kubecortex_core::{
    EdgeSource, EdgeStyle, NamespaceScope, NodeId, NodeKind, Placed, Readiness, Tone, TopologyEdge,
    TopologyGraph, TopologyLayout, TopologyNode, TopologyOutcome, TopologySummary, TopologyView,
};
use std::time::{Duration, Instant};

fn node(kind: NodeKind, name: String) -> TopologyNode {
    TopologyNode {
        id: NodeId(format!("{kind:?}/{name}")),
        kind,
        namespace: Some("payments".to_owned()),
        name,
        port: None,
        readiness: Readiness::Counts { ready: 3, total: 3 },
        tone: Tone::Ok,
        lines: None,
    }
}

fn big_view() -> TopologyView {
    let mut nodes = Vec::new();
    let mut placed = Vec::new();
    let groups = [
        (NodeKind::Ingress, 20u16, 0u16),
        (NodeKind::Service, 100, 1),
        (NodeKind::Deployment, 157, 2),
    ];
    for (kind, count, layer) in groups {
        for row in 0..count {
            let n = node(kind, format!("obj-{row:03}"));
            placed.push(Placed {
                node: n.id.clone(),
                layer,
                row,
            });
            nodes.push(n);
        }
    }
    let id = |kind: NodeKind, i: usize| NodeId(format!("{kind:?}/obj-{i:03}"));
    let mut edges = Vec::new();
    for i in 0..100 {
        edges.push(TopologyEdge {
            from: id(NodeKind::Ingress, i % 20),
            to: id(NodeKind::Service, i),
            source: EdgeSource::IngressRule {
                host: None,
                path: "/".to_owned(),
            },
            why: "rule".to_owned(),
            style: EdgeStyle::Plain,
        });
        edges.push(TopologyEdge {
            from: id(NodeKind::Service, i),
            to: id(NodeKind::Deployment, i),
            source: EdgeSource::EnvHost {
                var: "X".to_owned(),
            },
            why: "env".to_owned(),
            style: EdgeStyle::Plain,
        });
    }
    let summary = TopologySummary::of(&nodes, edges.len());
    TopologyView {
        graph: TopologyGraph {
            nodes,
            edges,
            cap: None,
            missing: Vec::new(),
            resource_backends: 0,
            summary,
        },
        layout: TopologyLayout {
            layers: 3,
            rows: 157,
            placed,
            reversed_edges: Vec::new(),
        },
    }
}

#[test]
fn a_277_object_topology_frame_stays_under_the_responsiveness_budget() {
    let outcome = TopologyOutcome::View(big_view());
    let mut h = Harness::builder()
        .with_size(vec2(1135.0, 760.0))
        .build_ui_state(
            |ui, (state, outcome): &mut (State, TopologyOutcome)| {
                if !ready(ui.ctx()) {
                    return;
                }
                preview(
                    ui,
                    &Theme::light(),
                    "staging-eu",
                    &NamespaceScope::All,
                    state,
                    outcome,
                );
            },
            (State::default(), outcome),
        );
    h.run_steps(4);
    let mut worst = Duration::ZERO;
    for _ in 0..20 {
        let start = Instant::now();
        h.step();
        worst = worst.max(start.elapsed());
    }
    eprintln!("topology 277 nodes: worst frame {worst:?}");
    assert!(worst < Duration::from_millis(100), "worst frame {worst:?}");
}
