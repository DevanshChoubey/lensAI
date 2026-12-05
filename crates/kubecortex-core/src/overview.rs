//! What the Overview screen shows and the figures behind the Nodes list's CPU and Memory columns
//! (Wave 4). Built in `kubecortex-api` from the watches' latest results (rule C5).

use crate::{
    Cell, EventRow, NodeReady, Problem, QuantityError, QueryResult, ResourceKind, Tone,
    parse_bytes, parse_cpu_millis,
};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One node's resource use, from `metrics.k8s.io`. Exact integers (rule A8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeUsage {
    /// The node name.
    pub node: String,
    /// CPU in use, in millicores, rounded up from the reported quantity.
    pub cpu_millis: u64,
    /// Memory in use, in bytes, rounded up from the reported quantity.
    pub memory_bytes: u64,
    /// When metrics-server sampled it (`NodeMetrics.timestamp`).
    pub at: SystemTime,
}

impl NodeUsage {
    /// Builds a usage figure from the quantities `NodeMetrics.usage` carries (`cpu` in
    /// nanocores, `memory` in `Ki`, as metrics-server writes them).
    ///
    /// # Errors
    ///
    /// [`QuantityError`] when either quantity is not exact (malformed, negative, too large).
    pub fn parse(
        node: &str,
        cpu: &str,
        memory: &str,
        at: SystemTime,
    ) -> Result<Self, QuantityError> {
        Ok(Self {
            node: node.to_owned(),
            cpu_millis: parse_cpu_millis(cpu)?,
            memory_bytes: parse_bytes(memory)?,
            at,
        })
    }
}

/// The CPU and Memory cells of one node in the Nodes list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeUsageCells {
    /// CPU use, for example `420m (10%)`; `Cell::Unknown` when there is no figure.
    pub cpu: Cell,
    /// Memory use, for example `6.5 GiB (40%)`; `Cell::Unknown` when there is no figure.
    pub memory: Cell,
    /// CPU use as a whole percent of allocatable, rounded down as the cell's label shows it:
    /// the column's sort key. `None` when there is no figure or no allocatable (sorts last).
    pub cpu_percent: Option<u32>,
    /// Memory use as a whole percent of allocatable (see `cpu_percent`).
    pub memory_percent: Option<u32>,
}

/// A figure that is a number only when it was counted (rule A1: never 0 for "not yet known").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CountState {
    /// Counted from a complete list.
    Counted,
    /// Counted from a list that covers only part of what was asked: a lower bound, not a total.
    Partial,
    /// The watch has not answered yet (or was not opened). There is no number.
    Loading,
    /// RBAC refuses the list. There is no number.
    Forbidden,
    /// The list failed or is not supported. There is no number.
    Failed,
}

/// "`have` of `of`", as the Overview's stat cards show (3 / 4 nodes ready).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    /// How many are in the good state. `None` unless [`CountState::Counted`] or
    /// [`CountState::Partial`].
    pub have: Option<u32>,
    /// How many there are. `None` unless [`CountState::Counted`] or [`CountState::Partial`].
    pub of: Option<u32>,
    /// Whether the numbers can be trusted as totals.
    pub state: CountState,
    /// What is not counted in `have`, for the card's small line: node and deployment names,
    /// sorted; for pods, `"<n> <status>"` words (for example `3 CrashLoopBackOff`), most
    /// first, then by word. Empty when everything is in the good state or there is no number.
    pub unmet: Vec<String>,
    /// How the card is coloured, decided by `kubecortex-api`: `Ok` when the count is complete and
    /// everything is in the good state; the card's shortfall tone (`Bad` for nodes and pods,
    /// `Warn` for deployments, as the mock paints them) when something is short; `Idle` when
    /// there is no verdict (partial, loading, forbidden, failed).
    pub tone: Tone,
}

/// One row of the "Objects by kind" table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindCount {
    /// The kind: pods, deployments, the "other kinds" and secrets all have one.
    pub kind: ResourceKind,
    /// How many objects; `None` unless [`CountState::Counted`] or [`CountState::Partial`].
    pub count: Option<u32>,
    /// How many are not ready, for kinds that have a readiness (pods, deployments, stateful
    /// sets, daemon sets); `None` for the others, and for any kind whose number is unknown.
    pub not_ready: Option<u32>,
    /// Whether `count` is a total, a lower bound or missing.
    pub state: CountState,
    /// How the not-ready figure is coloured: `Bad` when it is above 0 (the mock paints it red),
    /// `Idle` for 0 (muted) and when there is no figure.
    pub not_ready_tone: Tone,
}

/// A node left out of the capacity totals, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludedNode {
    /// The node name.
    pub node: String,
    /// Its readiness: `NotReady` or `Unknown`.
    pub ready: NodeReady,
}

/// Cluster capacity and use over the nodes that count. Only `Ready` nodes with a usage sample
/// and reported allocatable are summed. `NotReady` and `Unknown` nodes are left out and named
/// in `excluded` (the mock says so: "the `NotReady` node's capacity is left out and named").
/// Any other node that cannot be summed exactly is named in the result's `Partial` scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capacity {
    /// CPU in use over the counted nodes, in millicores.
    pub cpu_used_millis: u64,
    /// CPU allocatable over the counted nodes, in millicores.
    pub cpu_allocatable_millis: u64,
    /// Memory in use over the counted nodes, in bytes.
    pub memory_used_bytes: u64,
    /// Memory allocatable over the counted nodes, in bytes.
    pub memory_allocatable_bytes: u64,
    /// CPU use as a whole percent of allocatable: `used * 100 / allocatable` rounded half up
    /// (the mock's `Math.round`), in integer arithmetic. `None` when allocatable is 0.
    pub cpu_percent: Option<u32>,
    /// Memory use as a whole percent of allocatable, rounded as `cpu_percent` is.
    pub memory_percent: Option<u32>,
    /// CPU ring tone: `Ok` below 80% of allocatable, `Warn` from 80%, `Bad` from 90% (the
    /// thresholds of the node usage cells); `Idle` when there is no percent.
    pub cpu_tone: Tone,
    /// Memory ring tone, by the same thresholds.
    pub memory_tone: Tone,
    /// How many nodes the sums cover.
    pub nodes_counted: u32,
    /// The nodes left out because they are not ready, sorted by name.
    pub excluded: Vec<ExcludedNode>,
    /// When the oldest of the counted usage samples was taken (rule A2).
    pub sampled_at: SystemTime,
}

/// What the Overview screen shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    /// Nodes with a `Ready` condition of `True`, out of all nodes.
    pub nodes_ready: Count,
    /// Pods that are `Running` with every container ready, out of all pods.
    pub pods_running: Count,
    /// Deployments whose available replicas reach their desired replicas, out of all.
    pub deployments_available: Count,
    /// The API server's version (`vX.Y.Z`), when it was read.
    pub control_plane: Option<String>,
    /// The first five problems, in the problem engine's order. Empty means none were found in
    /// what was readable; the result's scope says what was not readable.
    pub attention: Vec<Problem>,
    /// Capacity and use. `None` while the metrics have not been read yet; `Unsupported` with
    /// reason "no metrics server" when the cluster has none (never zero use).
    pub capacity: Option<QueryResult<Capacity>>,
    /// Objects by kind, in the mock's order: Pods, Deployments, `StatefulSets`, `DaemonSets`, Jobs,
    /// Services, Ingresses, `ConfigMaps`, Secrets.
    pub by_kind: Vec<KindCount>,
    /// The latest five warning events.
    pub warnings: Vec<EventRow>,
}
