//! Capacity for the Overview and the CPU and Memory cells of the Nodes list, from node rows and
//! metrics-server samples. Exact integer arithmetic (rule A8); a figure that cannot be summed
//! exactly is named, never guessed (rule A1).

use super::Api;
use super::derived::Input;
use lensai_core::{
    Capacity, Cell, ExcludedNode, Freshness, NodeReady, NodeRow, NodeUsage, NodeUsageCells,
    QueryResult, ResultScope, Snapshot, Tone,
};
use std::collections::BTreeMap;

/// A node's use at or above this percent of allocatable is drawn `Warn`. A product choice, not a
/// Kubernetes fact.
const WARN_PERCENT: u128 = 80;
/// At or above this percent it is drawn `Bad`.
const BAD_PERCENT: u128 = 90;

impl Api {
    /// The CPU and Memory cells of each node in the Nodes list, keyed by node name. With no
    /// usable metrics every node gets `Cell::Unknown` naming why ("no metrics server"): never an
    /// empty cell or a zero (rule A1). A node with a sample but no reported allocatable shows the
    /// use without a percentage.
    pub fn node_usage(
        nodes: &[NodeRow],
        metrics: &QueryResult<Vec<NodeUsage>>,
    ) -> BTreeMap<String, NodeUsageCells> {
        let samples = match metrics {
            QueryResult::Value(snapshot) => &snapshot.value,
            QueryResult::Unsupported { reason } => return all_unknown(nodes, reason),
            QueryResult::Error(error) => return all_unknown(nodes, &error.to_string()),
        };
        nodes
            .iter()
            .map(|node| {
                let cells = if let Some(usage) = samples.iter().find(|u| u.node == node.name) {
                    let (cpu, cpu_percent) =
                        usage_cell(usage.cpu_millis, node.allocatable_cpu_millis, fmt_cpu);
                    let (memory, memory_percent) =
                        usage_cell(usage.memory_bytes, node.allocatable_memory_bytes, fmt_bytes);
                    NodeUsageCells {
                        cpu,
                        memory,
                        cpu_percent,
                        memory_percent,
                    }
                } else {
                    let unknown = || Cell::Unknown {
                        reason: "metrics-server has no sample for this node".to_owned(),
                    };
                    NodeUsageCells {
                        cpu: unknown(),
                        memory: unknown(),
                        cpu_percent: None,
                        memory_percent: None,
                    }
                };
                (node.name.clone(), cells)
            })
            .collect()
    }
}

fn all_unknown(nodes: &[NodeRow], reason: &str) -> BTreeMap<String, NodeUsageCells> {
    nodes
        .iter()
        .map(|node| {
            let unknown = || Cell::Unknown {
                reason: reason.to_owned(),
            };
            (
                node.name.clone(),
                NodeUsageCells {
                    cpu: unknown(),
                    memory: unknown(),
                    cpu_percent: None,
                    memory_percent: None,
                },
            )
        })
        .collect()
}

/// One cell: the use, and its percent of allocatable (rounded down) when allocatable is known.
/// The percent comes back too, as the column's sort key.
fn usage_cell(
    used: u64,
    allocatable: Option<u64>,
    format: fn(u64) -> String,
) -> (Cell, Option<u32>) {
    if let Some(total) = allocatable.filter(|total| *total > 0) {
        let percent = u128::from(used) * 100 / u128::from(total);
        let cell = Cell::Status {
            tone: tone_of(used, total),
            label: format!("{} ({percent}%)", format(used)),
        };
        return (cell, u32::try_from(percent).ok());
    }
    let cell = Cell::Status {
        tone: Tone::Idle,
        label: format(used),
    };
    (cell, None)
}

/// The tone of `used` out of `total`: `Warn` from 80% and `Bad` from 90%, compared exactly
/// (`used * 100 >= 80 * total`), so 79.9% is not 80%. `Idle` when `total` is 0.
fn tone_of(used: u64, total: u64) -> Tone {
    if total == 0 {
        return Tone::Idle;
    }
    let scaled = u128::from(used) * 100;
    let total = u128::from(total);
    if scaled >= BAD_PERCENT * total {
        Tone::Bad
    } else if scaled >= WARN_PERCENT * total {
        Tone::Warn
    } else {
        Tone::Ok
    }
}

/// `used * 100 / total` rounded half up (the mock's `Math.round`), in integer arithmetic.
/// `None` when `total` is 0: there is no share of nothing.
fn percent_half_up(used: u64, total: u64) -> Option<u32> {
    let total = u128::from(total);
    if total == 0 {
        return None;
    }
    u32::try_from((u128::from(used) * 200 + total) / (2 * total)).ok()
}

/// Millicores as `420m`.
fn fmt_cpu(millis: u64) -> String {
    format!("{millis}m")
}

/// Bytes in the largest binary unit that keeps the number at least 1, with one decimal truncated
/// (display only): `6.5 GiB`, `512.0 MiB`, `900 B`.
fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [(&str, u128); 3] = [("GiB", 1 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
    let b = u128::from(bytes);
    for (name, size) in UNITS {
        if b >= size {
            let tenths = b * 10 / size;
            return format!("{}.{} {name}", tenths / 10, tenths % 10);
        }
    }
    format!("{bytes} B")
}

/// The capacity of the nodes that count. `None` while the metrics or the node list have not
/// answered. See [`Capacity`] for which nodes count.
pub(super) fn capacity(
    nodes: &Input<'_, NodeRow>,
    metrics: Option<&QueryResult<Vec<NodeUsage>>>,
) -> Option<QueryResult<Capacity>> {
    let metrics = metrics?;
    let usage = match metrics {
        QueryResult::Value(snapshot) => snapshot,
        QueryResult::Unsupported { reason } => {
            return Some(QueryResult::Unsupported {
                reason: reason.clone(),
            });
        }
        QueryResult::Error(error) => return Some(QueryResult::Error(error.clone())),
    };
    let node_list = match nodes {
        Input::NotWatched | Input::Connecting => return None,
        Input::Result(QueryResult::Value(snapshot)) => snapshot,
        Input::Result(QueryResult::Unsupported { reason }) => {
            return Some(unsupported(format!(
                "capacity needs the node list: {reason}"
            )));
        }
        Input::Result(QueryResult::Error(error)) => {
            return Some(unsupported(format!(
                "capacity needs the node list, which failed: {error}"
            )));
        }
    };
    Some(sum_capacity(node_list, usage))
}

fn unsupported(reason: String) -> QueryResult<Capacity> {
    QueryResult::Unsupported { reason }
}

/// Sums the nodes that count.
fn sum_capacity(
    node_list: &Snapshot<Vec<NodeRow>>,
    usage: &Snapshot<Vec<NodeUsage>>,
) -> QueryResult<Capacity> {
    let mut sums = Sums::default();
    let mut excluded = Vec::new();
    let mut missing = Vec::new();
    let mut ordered: Vec<&NodeRow> = node_list.value.iter().collect();
    ordered.sort_by(|a, b| a.name.cmp(&b.name));
    for node in ordered {
        match node.ready {
            NodeReady::NotReady | NodeReady::Unknown => excluded.push(ExcludedNode {
                node: node.name.clone(),
                ready: node.ready,
            }),
            NodeReady::Ready => {
                let sample = usage.value.iter().find(|u| u.node == node.name);
                match (
                    sample,
                    node.allocatable_cpu_millis,
                    node.allocatable_memory_bytes,
                ) {
                    (Some(u), Some(cpu), Some(mem)) => {
                        if sums.add(u, cpu, mem).is_none() {
                            return unsupported("the capacity sums overflow 64 bits".to_owned());
                        }
                    }
                    (None, _, _) => missing.push(format!("node {}: no usage sample", node.name)),
                    (Some(_), None, _) | (Some(_), _, None) => {
                        missing.push(format!("node {}: allocatable not reported", node.name));
                    }
                }
            }
        }
    }
    if let ResultScope::Partial { missing: m } = &node_list.scope {
        missing.extend(m.iter().map(|what| format!("nodes: {what}")));
    }
    let Some(sampled_at) = sums.sampled_at else {
        return unsupported(
            "no ready node has both a usage sample and reported allocatable".to_owned(),
        );
    };
    missing.sort();
    let scope = if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    };
    QueryResult::Value(Snapshot {
        value: Capacity {
            cpu_used_millis: sums.cpu_used,
            cpu_allocatable_millis: sums.cpu_total,
            memory_used_bytes: sums.mem_used,
            memory_allocatable_bytes: sums.mem_total,
            cpu_percent: percent_half_up(sums.cpu_used, sums.cpu_total),
            memory_percent: percent_half_up(sums.mem_used, sums.mem_total),
            cpu_tone: tone_of(sums.cpu_used, sums.cpu_total),
            memory_tone: tone_of(sums.mem_used, sums.mem_total),
            nodes_counted: sums.nodes,
            excluded,
            sampled_at,
        },
        freshness: node_list
            .freshness
            .least_fresh(usage.freshness)
            .least_fresh(Freshness::Snapshot { at: sampled_at }),
        scope,
    })
}

/// Running exact sums.
#[derive(Default)]
struct Sums {
    cpu_used: u64,
    cpu_total: u64,
    mem_used: u64,
    mem_total: u64,
    nodes: u32,
    sampled_at: Option<std::time::SystemTime>,
}

impl Sums {
    /// Adds one node; `None` when a sum would overflow.
    fn add(&mut self, usage: &NodeUsage, cpu_total: u64, mem_total: u64) -> Option<()> {
        self.cpu_used = self.cpu_used.checked_add(usage.cpu_millis)?;
        self.cpu_total = self.cpu_total.checked_add(cpu_total)?;
        self.mem_used = self.mem_used.checked_add(usage.memory_bytes)?;
        self.mem_total = self.mem_total.checked_add(mem_total)?;
        self.nodes = self.nodes.checked_add(1)?;
        self.sampled_at = Some(self.sampled_at.map_or(usage.at, |t| t.min(usage.at)));
        Some(())
    }
}
