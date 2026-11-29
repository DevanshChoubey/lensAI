//! Topology (Wave 6): what the graph is built from, the graph, and where each node sits.
//!
//! Inputs hold only what edges need. An environment value is reduced to host and port when it is
//! read and the original string is dropped, because a value can be a URL with credentials, and
//! a `valueFrom` reference is never resolved (rule D7). Layout positions are integers (rule A8):
//! the screen multiplies layer and row by node size and gap.

use crate::{QueryErrorKind, Tone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The most nodes the graph draws. Past it the graph keeps what is not ready first.
pub const TOPOLOGY_NODE_CAP: usize = 150;

/// The workload kinds the graph reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WorkloadKind {
    /// A Deployment.
    Deployment,
    /// A `StatefulSet`.
    StatefulSet,
    /// A `DaemonSet`.
    DaemonSet,
}

/// A port a rule or a Service names: a number or a name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PortRef {
    /// A port number.
    Number(u16),
    /// A named port.
    Name(String),
}

/// Where an Ingress rule sends traffic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IngressBackend {
    /// A Service in the Ingress's namespace.
    Service {
        /// The Service's name.
        name: String,
        /// The port, when the rule names one.
        port: Option<PortRef>,
    },
    /// A `resource` backend: not drawn, counted in the footer.
    Resource,
}

/// One rule of an Ingress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngressRule {
    /// The host, `None` for a rule that matches every host.
    pub host: Option<String>,
    /// The path.
    pub path: String,
    /// Where it sends.
    pub backend: IngressBackend,
}

/// An Ingress, as much of it as the graph needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngressInput {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// Its rules.
    pub rules: Vec<IngressRule>,
    /// Its `defaultBackend`.
    pub default_backend: Option<IngressBackend>,
}

/// A Service, as much of it as the graph needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInput {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// Its selector. Empty for a Service with none (it selects no workload).
    pub selector: BTreeMap<String, String>,
    /// Its port numbers.
    pub ports: Vec<u16>,
}

/// An environment value reduced at read time to the host and port it names. The original string
/// is dropped (rule D7); a `valueFrom` reference never becomes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvHostRef {
    /// The variable's name, for the "why this edge exists" line.
    pub var: String,
    /// The host.
    pub host: String,
    /// The port, when the value had one.
    pub port: Option<u16>,
}

/// A workload, as much of it as the graph needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadInput {
    /// The kind.
    pub kind: WorkloadKind,
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// The labels of its pod template.
    pub pod_labels: BTreeMap<String, String>,
    /// Hosts its plain environment values name.
    pub env_hosts: Vec<EnvHostRef>,
    /// How many replicas it wants.
    pub desired: u32,
    /// How many are ready.
    pub ready: u32,
}

/// The ready and total endpoints of the `EndpointSlices` of one Service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointsInput {
    /// The Service's namespace.
    pub namespace: String,
    /// The Service's name.
    pub service: String,
    /// Endpoints that are ready.
    pub ready: u32,
    /// All its endpoints.
    pub total: u32,
}

/// A kind the graph could not read, and why. Never silence (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingKind {
    /// The kind, as the screen names it: `Ingress`, `Service`, `Deployment`, `StatefulSet`,
    /// `DaemonSet` or `EndpointSlice`.
    pub kind: String,
    /// Why it is missing.
    pub why: QueryErrorKind,
}

/// What the topology watches merge into (rule A1: a forbidden kind is in `missing`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TopologyInputs {
    /// The Ingresses.
    pub ingresses: Vec<IngressInput>,
    /// The Services.
    pub services: Vec<ServiceInput>,
    /// The Deployments, `StatefulSets` and `DaemonSets`.
    pub workloads: Vec<WorkloadInput>,
    /// Endpoint counts per Service. Empty when `EndpointSlices` were not readable.
    pub endpoints: Vec<EndpointsInput>,
    /// The kinds that could not be listed, sorted by kind.
    pub missing: Vec<MissingKind>,
    /// The kinds whose first answer has not arrived, in watch order. Non-empty only while the
    /// watches connect, and then `topology_view` answers [`TopologyOutcome::Connecting`], never a
    /// graph or "no workloads".
    pub pending: Vec<String>,
}

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NodeKind {
    /// An Ingress (the layer on the left).
    Ingress,
    /// A Service.
    Service,
    /// A Deployment.
    Deployment,
    /// A `StatefulSet`.
    StatefulSet,
    /// A `DaemonSet`.
    DaemonSet,
    /// A host outside the cluster, reached from an environment value.
    ExternalHost,
    /// A Service in a namespace outside the scope an in-scope object links to (dashed).
    OutOfScope,
    /// A box standing where a kind would sit when it could not be read (dashed), or `+ N more
    /// objects` when the cap hid some.
    Placeholder,
}

impl NodeKind {
    /// The sort rank: Ingress, Service, workloads, hosts, placeholders (the layout's order).
    pub fn rank(self) -> u8 {
        match self {
            Self::Ingress => 0,
            Self::Service => 1,
            Self::Deployment => 2,
            Self::StatefulSet => 3,
            Self::DaemonSet => 4,
            Self::ExternalHost => 5,
            Self::OutOfScope => 6,
            Self::Placeholder => 7,
        }
    }

    /// The word on the node's first line, as the mock draws it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ingress => "Ingress",
            Self::Service => "Service",
            Self::Deployment => "Deployment",
            Self::StatefulSet => "StatefulSet",
            Self::DaemonSet => "DaemonSet",
            Self::ExternalHost => "External host",
            Self::OutOfScope => "Outside scope",
            Self::Placeholder => "Not drawn",
        }
    }

    /// Whether this kind is an object of the graph (counted in the header) rather than a dashed
    /// stand-in for something out of scope, hidden or unreadable.
    pub fn is_object(self) -> bool {
        match self {
            Self::Ingress
            | Self::Service
            | Self::Deployment
            | Self::StatefulSet
            | Self::DaemonSet
            | Self::ExternalHost => true,
            Self::OutOfScope | Self::Placeholder => false,
        }
    }

    /// Whether the node is drawn dashed (outside the cluster, outside the scope or missing).
    pub fn is_dashed(self) -> bool {
        match self {
            Self::ExternalHost | Self::OutOfScope | Self::Placeholder => true,
            Self::Ingress
            | Self::Service
            | Self::Deployment
            | Self::StatefulSet
            | Self::DaemonSet => false,
        }
    }
}

/// Identifies a node of one graph: `Kind/namespace/name`, stable for the same inputs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NodeId(pub String);

/// How ready a node is, in the engine's words (rule C5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Readiness {
    /// `ready` of `total` replicas or endpoints.
    Counts {
        /// How many are ready.
        ready: u32,
        /// How many there should be.
        total: u32,
    },
    /// Not checked: an external host, or `EndpointSlices` that could not be read.
    NotChecked,
}

impl Readiness {
    /// The side panel's words: `1 of 3 ready`, or `Not checked`.
    pub fn label(self) -> String {
        match self {
            Self::Counts { ready, total } => format!("{ready} of {total} ready"),
            Self::NotChecked => "Not checked".to_owned(),
        }
    }

    /// The short form drawn on a workload's node: `1/3`.
    pub fn short(self) -> Option<String> {
        match self {
            Self::Counts { ready, total } => Some(format!("{ready}/{total}")),
            Self::NotChecked => None,
        }
    }
}

/// One node of the graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyNode {
    /// Its id.
    pub id: NodeId,
    /// What it stands for.
    pub kind: NodeKind,
    /// Its namespace, `None` for an external host or a placeholder.
    pub namespace: Option<String>,
    /// Its name (a host for an external host; "not readable" or "+ 262 more objects" for a
    /// placeholder).
    pub name: String,
    /// The port, for an external host.
    pub port: Option<u16>,
    /// How ready it is.
    pub readiness: Readiness,
    /// Its colour: Bad when none are ready or fewer than half are, Warn when at least half but
    /// not all are, Ok when all are, Idle when not checked (rule C5).
    pub tone: Tone,
    /// The card's two text lines when the engine words them itself: a placeholder says
    /// "Ingresses" over "not readable", or "Hidden" over "+ 262 more objects" (the mock's two
    /// boxes). `None` for every other node, whose card is drawn from its kind, namespace, port,
    /// name and readiness.
    pub lines: Option<CardLines>,
}

/// The two text lines of a placeholder's card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardLines {
    /// The small first line.
    pub first: String,
    /// The bold second line.
    pub second: String,
}

impl CardLines {
    /// The lines of a stand-in for a kind that could not be read: the kind in the plural over
    /// "not readable".
    pub fn unreadable(kind_plural: &str) -> Self {
        Self {
            first: kind_plural.to_owned(),
            second: "not readable".to_owned(),
        }
    }

    /// The lines of the `+ N more objects` box the cap leaves.
    pub fn hidden(count: u32) -> Self {
        Self {
            first: "Hidden".to_owned(),
            second: format!("+ {count} more objects"),
        }
    }
}

/// Why an edge exists (the side panel's "Why these edges exist").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeSource {
    /// An Ingress rule sends to the Service.
    IngressRule {
        /// The rule's host.
        host: Option<String>,
        /// The rule's path.
        path: String,
    },
    /// The Service's selector matches the workload's pod labels.
    ServiceSelector {
        /// The selector, sorted by key.
        selector: BTreeMap<String, String>,
    },
    /// An environment variable of the workload names the target.
    EnvHost {
        /// The variable's name.
        var: String,
    },
}

/// How an edge is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeStyle {
    /// Solid grey.
    Plain,
    /// Red: the target is not fully ready.
    Bad,
    /// Dotted: the target is outside the cluster.
    Dotted,
}

/// One edge. Edges are not traffic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyEdge {
    /// The node it leaves.
    pub from: NodeId,
    /// The node it reaches.
    pub to: NodeId,
    /// Why it exists.
    pub source: EdgeSource,
    /// The sentence the side panel shows, for example `Service selector app=checkout-api matches
    /// Deployment checkout-api`.
    pub why: String,
    /// How it is drawn.
    pub style: EdgeStyle,
}

/// A kind whose objects the cap hid, with how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenCount {
    /// The kind.
    pub kind: NodeKind,
    /// How many objects of it are hidden.
    pub count: u32,
}

/// What the cap did: set only when objects were hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapNotice {
    /// How many objects the scope has.
    pub total: u32,
    /// How many are drawn.
    pub shown: u32,
    /// The hidden objects by kind, sorted by kind rank.
    pub hidden: Vec<HiddenCount>,
    /// How many hidden objects are not ready. Zero is "every not-ready object is shown"; more is
    /// the mock's "capped, many failing".
    pub hidden_not_ready: u32,
}

impl CapNotice {
    /// How many objects are hidden.
    pub fn hidden_total(&self) -> u32 {
        self.hidden.iter().map(|h| h.count).sum()
    }
}

/// A kind that could not be read, drawn as a dashed placeholder with the notice naming it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingNode {
    /// The kind, as in [`MissingKind`].
    pub kind: String,
    /// Why.
    pub why: QueryErrorKind,
    /// The placeholder node standing where the kind would sit.
    pub node: NodeId,
}

/// The graph built from the inputs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TopologyGraph {
    /// The nodes, sorted by (kind rank, namespace, name) (rule A7).
    pub nodes: Vec<TopologyNode>,
    /// The edges, sorted by (from, to).
    pub edges: Vec<TopologyEdge>,
    /// Set when the cap hid objects.
    pub cap: Option<CapNotice>,
    /// The kinds that could not be read.
    pub missing: Vec<MissingNode>,
    /// How many `resource` Ingress backends were not drawn (the footer line says so).
    pub resource_backends: u32,
    /// The counts for the header line, worked out by the engine (rule C5).
    pub summary: TopologySummary,
}

/// What the header line says about a graph: counts of what the graph holds, never of cluster
/// state. Stand-in boxes (a kind that could not be read, the `+ N more objects` box and objects
/// outside the scope) are not objects.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TopologySummary {
    /// The objects the graph holds: Ingresses, Services, workloads and external hosts.
    pub objects: u32,
    /// The links between nodes.
    pub edges: u32,
    /// The namespaces of those objects, the one with the most objects first, ties by name (the
    /// mock's "payments and checkout": four payments objects, three checkout).
    pub namespaces: Vec<String>,
}

impl TopologySummary {
    /// The summary of a graph made of `nodes` and `edges` links.
    pub fn of(nodes: &[TopologyNode], edges: usize) -> Self {
        let mut per: BTreeMap<&str, u32> = BTreeMap::new();
        let mut objects: u32 = 0;
        for node in nodes.iter().filter(|n| n.kind.is_object()) {
            objects = objects.saturating_add(1);
            if let Some(ns) = node.namespace.as_deref() {
                let held = per.entry(ns).or_insert(0);
                *held = held.saturating_add(1);
            }
        }
        let mut ordered: Vec<(&str, u32)> = per.into_iter().collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        Self {
            objects,
            edges: u32::try_from(edges).unwrap_or(u32::MAX),
            namespaces: ordered.into_iter().map(|(ns, _)| ns.to_owned()).collect(),
        }
    }
}

/// One node's cell in the layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// The node.
    pub node: NodeId,
    /// Its layer, from 0 at the left.
    pub layer: u16,
    /// Its row within the layer, from 0 at the top.
    pub row: u16,
}

/// Where each node sits. Integers only (rule A8).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TopologyLayout {
    /// How many layers there are.
    pub layers: u16,
    /// The most rows in any layer.
    pub rows: u16,
    /// Every node's cell, in node order.
    pub placed: Vec<Placed>,
    /// Indexes into [`TopologyGraph::edges`] of the edges the cycle breaking reversed (drawn as
    /// any edge).
    pub reversed_edges: Vec<u32>,
}

/// What the topology engine made of the inputs (rule A1): a graph to draw, or the state to draw
/// instead. The screen never decides between "no workloads" and "no access" itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopologyOutcome {
    /// Not every watch has answered yet: nothing is drawn as current, and the kinds still
    /// waited for are named. This is not an empty cluster and not a refusal (rule A1).
    Connecting {
        /// The kinds that have not answered, in watch order (`Ingress`, `EndpointSlice`, ...).
        waiting: Vec<String>,
    },
    /// A graph with its layout.
    View(TopologyView),
    /// Every kind was listed and there is no workload in scope: the empty state.
    NoWorkloads,
    /// Every workload kind is forbidden or failed: the page-level "no access" panel, never "no
    /// workloads".
    NoAccess {
        /// The kinds that could not be read, with why.
        kinds: Vec<MissingKind>,
    },
    /// The engine does not handle this; `reason` says what is missing.
    Unsupported {
        /// What is not handled, in words a user can act on.
        reason: String,
    },
}

/// The graph with its layout: what the screen draws.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TopologyView {
    /// The graph.
    pub graph: TopologyGraph,
    /// Where its nodes sit.
    pub layout: TopologyLayout,
}

impl TopologyView {
    /// The cell of `node`, if it is placed.
    pub fn placed(&self, node: &NodeId) -> Option<&Placed> {
        self.layout.placed.iter().find(|p| &p.node == node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_words_are_the_mocks() {
        // provenance: mock TOPO nodes: Service ep "1 of 3 ready", Deployment rd "1/3", an
        // external host "Not checked".
        let r = Readiness::Counts { ready: 1, total: 3 };
        assert_eq!(r.label(), "1 of 3 ready");
        assert_eq!(r.short().as_deref(), Some("1/3"));
        assert_eq!(Readiness::NotChecked.label(), "Not checked");
        assert_eq!(Readiness::NotChecked.short(), None);
    }

    #[test]
    fn the_cap_is_150() {
        // provenance: plan (docs/plans/wave-6.md): "Cap: 150 nodes"; mock "Showing 150 of 412".
        assert_eq!(TOPOLOGY_NODE_CAP, 150);
    }

    #[test]
    fn the_hidden_total_adds_the_kinds() {
        // provenance: mock capped state: 61 Deployments, 4 StatefulSets, 9 DaemonSets, 134
        // Services and 54 Ingresses are hidden; 61+4+9+134+54 = 262.
        let notice = CapNotice {
            total: 412,
            shown: 150,
            hidden: [
                (NodeKind::Ingress, 54),
                (NodeKind::Service, 134),
                (NodeKind::Deployment, 61),
                (NodeKind::StatefulSet, 4),
                (NodeKind::DaemonSet, 9),
            ]
            .into_iter()
            .map(|(kind, count)| HiddenCount { kind, count })
            .collect(),
            hidden_not_ready: 0,
        };
        assert_eq!(notice.hidden_total(), 262);
        assert_eq!(notice.total - notice.shown, notice.hidden_total());
    }

    #[test]
    fn node_ranks_put_ingresses_first_and_placeholders_last() {
        // provenance: plan layout rule "sort nodes by (kind rank, namespace, name)"; the
        // mock draws Ingress, Service, workload, external host left to right.
        let order = [
            NodeKind::Ingress,
            NodeKind::Service,
            NodeKind::Deployment,
            NodeKind::StatefulSet,
            NodeKind::DaemonSet,
            NodeKind::ExternalHost,
            NodeKind::OutOfScope,
            NodeKind::Placeholder,
        ];
        let ranks: Vec<u8> = order.iter().map(|k| k.rank()).collect();
        let mut sorted = ranks.clone();
        sorted.sort_unstable();
        assert_eq!(ranks, sorted);
    }
}
