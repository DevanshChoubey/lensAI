//! The node cap (rule D3: say what was dropped). Keeps the not-ready nodes first, so a failing
//! object is never the one that is hidden, unless there are more of them than the cap allows.

use super::tone::is_not_ready;
use kubecortex_core::{
    CapNotice, CardLines, HiddenCount, NodeId, NodeKind, TOPOLOGY_NODE_CAP, Tone, TopologyEdge,
    TopologyNode,
};
use std::collections::{BTreeMap, BTreeSet};

/// What the cap left.
pub(super) struct Capped {
    /// The kept nodes and the placeholders, sorted.
    pub(super) nodes: Vec<TopologyNode>,
    /// The edges between kept nodes.
    pub(super) edges: Vec<TopologyEdge>,
    /// Set when objects were hidden.
    pub(super) notice: Option<CapNotice>,
}

/// Keeps at most [`TOPOLOGY_NODE_CAP`] nodes including `placeholders` (which are never hidden:
/// they say what could not be read).
///
/// Kept first: Bad nodes, then Warn nodes; then the neighbours of those (a node sharing an edge
/// with one); then the rest. Within each group by (namespace, kind rank, name). Edges survive
/// when both ends are kept. The `+ N more objects` box is not a node: [`CapNotice`] carries what
/// the screen needs to draw it.
pub(super) fn apply(
    nodes: Vec<TopologyNode>,
    edges: Vec<TopologyEdge>,
    placeholders: Vec<TopologyNode>,
) -> Capped {
    let budget = TOPOLOGY_NODE_CAP.saturating_sub(placeholders.len());
    if nodes.len() <= budget {
        return Capped {
            nodes: with_placeholders(nodes, placeholders),
            edges,
            notice: None,
        };
    }
    let failing: BTreeSet<&NodeId> = nodes
        .iter()
        .filter(|n| is_not_ready(n.tone))
        .map(|n| &n.id)
        .collect();
    let mut neighbours: BTreeSet<&NodeId> = BTreeSet::new();
    for e in &edges {
        if failing.contains(&e.from) {
            neighbours.insert(&e.to);
        }
        if failing.contains(&e.to) {
            neighbours.insert(&e.from);
        }
    }
    let mut ranked: Vec<(Priority, &TopologyNode)> = nodes
        .iter()
        .map(|n| (priority(n, &neighbours), n))
        .collect();
    ranked.sort_by(|(pa, a), (pb, b)| {
        (pa, super::sort_key(a), &a.id).cmp(&(pb, super::sort_key(b), &b.id))
    });
    let kept_ids: BTreeSet<NodeId> = ranked
        .iter()
        .take(budget)
        .map(|(_, n)| n.id.clone())
        .collect();
    let notice = notice(&nodes, &kept_ids);
    let (kept, _hidden): (Vec<TopologyNode>, Vec<TopologyNode>) =
        nodes.into_iter().partition(|n| kept_ids.contains(&n.id));
    let edges = edges
        .into_iter()
        .filter(|e| kept_ids.contains(&e.from) && kept_ids.contains(&e.to))
        .collect();
    let mut placeholders = placeholders;
    placeholders.push(more_node(notice.total.saturating_sub(notice.shown)));
    Capped {
        nodes: with_placeholders(kept, placeholders),
        edges,
        notice: Some(notice),
    }
}

/// The `+ N more objects` stand-in, which the mock draws dashed under the first layer.
fn more_node(hidden: u32) -> TopologyNode {
    TopologyNode {
        id: super::graph::node_id(NodeKind::Placeholder, None, "more", None),
        kind: NodeKind::Placeholder,
        namespace: None,
        name: format!("+ {hidden} more objects"),
        port: None,
        readiness: kubecortex_core::Readiness::NotChecked,
        tone: Tone::Idle,
        lines: Some(CardLines::hidden(hidden)),
    }
}

fn with_placeholders(
    mut nodes: Vec<TopologyNode>,
    placeholders: Vec<TopologyNode>,
) -> Vec<TopologyNode> {
    nodes.extend(placeholders);
    nodes.sort_by(|a, b| super::sort_key(a).cmp(&super::sort_key(b)));
    nodes
}

/// Lower is kept first: (group, Bad before Warn within the first group).
type Priority = (u8, u8);

fn priority(node: &TopologyNode, neighbours: &BTreeSet<&NodeId>) -> Priority {
    match node.tone {
        Tone::Bad => (0, 0),
        Tone::Warn => (0, 1),
        Tone::Ok | Tone::Idle => {
            if neighbours.contains(&node.id) {
                (1, 0)
            } else {
                (2, 0)
            }
        }
    }
}

/// Where a kind comes in the banner's sentence: the mock's "61 Deployments, 4 `StatefulSets`,
/// 9 `DaemonSets`, 134 Services and 54 Ingresses" (workloads first, then what reaches them).
fn hidden_order(kind: NodeKind) -> u8 {
    match kind {
        NodeKind::Deployment => 0,
        NodeKind::StatefulSet => 1,
        NodeKind::DaemonSet => 2,
        NodeKind::Service => 3,
        NodeKind::Ingress => 4,
        NodeKind::ExternalHost => 5,
        NodeKind::OutOfScope => 6,
        NodeKind::Placeholder => 7,
    }
}

/// What was hidden, by kind in the banner's order.
fn notice(nodes: &[TopologyNode], kept: &BTreeSet<NodeId>) -> CapNotice {
    let mut by_kind: BTreeMap<u8, (NodeKind, u32)> = BTreeMap::new();
    let mut hidden_not_ready: u32 = 0;
    for n in nodes.iter().filter(|n| !kept.contains(&n.id)) {
        let held = by_kind.entry(hidden_order(n.kind)).or_insert((n.kind, 0));
        held.1 = held.1.saturating_add(1);
        if is_not_ready(n.tone) {
            hidden_not_ready = hidden_not_ready.saturating_add(1);
        }
    }
    CapNotice {
        total: count(nodes.len()),
        shown: count(kept.len()),
        hidden: by_kind
            .into_values()
            .map(|(kind, count)| HiddenCount { kind, count })
            .collect(),
        hidden_not_ready,
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
