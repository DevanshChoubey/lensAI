//! The layered layout: integer layers and rows (rule A8), deterministic (rule A7), iterative
//! (rule D5: no recursion, so a long chain cannot overflow the stack).
//!
//! Steps, all over nodes in sort order (kind rank, namespace, name):
//!
//! 1. Break cycles with an iterative depth-first search, reversing each back edge.
//! 2. Layer by longest path (Kahn's algorithm, queue in sort order).
//! 3. Order each layer by four barycenter sweeps (down, up, down, up). Barycenters are compared
//!    by cross-multiplication, ties by previous row, then by sort order. Placeholders then move
//!    to just under the first node of their layer.

use kubecortex_core::{NodeId, NodeKind, Placed, TopologyGraph, TopologyLayout, TopologyNode};
use std::cmp::Ordering;
use std::collections::{BTreeMap, VecDeque};

/// How many barycenter sweeps run: down, up, down, up.
const SWEEPS: usize = 4;

/// The `MissingNode::kind` whose placeholder holds layer 0 alone.
const INGRESS: &str = "Ingress";

/// Lays out `graph`. Every node gets one layer and one row; an edge whose ends are not both
/// nodes is ignored. `reversed_edges` holds indexes into `graph.edges`.
///
/// A graph with a placeholder for unreadable Ingresses keeps layer 0 for it, so the dashed box
/// stands where the Ingresses would (every other node starts at layer 1).
pub fn layout(graph: &TopologyGraph) -> TopologyLayout {
    let n = graph.nodes.len();
    let order = sorted_order(&graph.nodes);
    let mut pos_of = vec![0_usize; n];
    for (pos, node) in order.iter().enumerate() {
        put(&mut pos_of, *node, pos);
    }
    let edges = pos_edges(graph, &pos_of);
    let mut succ: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for &(edge, from, to) in &edges {
        if let Some(list) = succ.get_mut(from) {
            list.push((to, edge));
        }
    }
    let reversed = break_cycles(&succ);
    let floor = layer_floors(graph, &order);
    let (dag_succ, dag_pred) = dag(&edges, &reversed, n);
    let layer = longest_path(&dag_succ, &floor);
    let last = placeholders_last(graph, &order);
    let rows = order_layers(&layer, &dag_succ, &dag_pred, &last);
    let placed = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let p = at(&pos_of, i, 0);
            Placed {
                node: node.id.clone(),
                layer: small(at(&layer, p, 0)),
                row: small(at(&rows, p, 0)),
            }
        })
        .collect();
    let layers = layer
        .iter()
        .max()
        .map_or(0, |max| small(max.saturating_add(1)));
    let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
    for l in &layer {
        *sizes.entry(*l).or_insert(0) += 1;
    }
    TopologyLayout {
        layers,
        rows: sizes.values().max().map_or(0, |m| small(*m)),
        placed,
        reversed_edges: reversed
            .iter()
            .map(|e| u32::try_from(*e).unwrap_or(u32::MAX))
            .collect(),
    }
}

fn at<T: Copy>(v: &[T], i: usize, default: T) -> T {
    v.get(i).copied().unwrap_or(default)
}

fn put<T>(v: &mut [T], i: usize, value: T) {
    if let Some(slot) = v.get_mut(i) {
        *slot = value;
    }
}

fn wide(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn small(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// The sort key of a node, shared with the graph (kind rank, namespace, name, port, id).
fn sort_key(node: &TopologyNode) -> (u8, &str, &str, Option<u16>, &str) {
    super::sort_key(node)
}

/// Node indexes in sort order.
fn sorted_order(nodes: &[TopologyNode]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|a, b| match (nodes.get(*a), nodes.get(*b)) {
        (Some(x), Some(y)) => sort_key(x).cmp(&sort_key(y)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    order
}

/// Edges as (edge index, from position, to position) over nodes in sort order, sorted by
/// (from, to, edge index). A self loop and an edge with an unknown end are left out.
fn pos_edges(graph: &TopologyGraph, pos_of: &[usize]) -> Vec<(usize, usize, usize)> {
    let mut index: BTreeMap<&NodeId, usize> = BTreeMap::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        index.entry(&node.id).or_insert(i);
    }
    let mut edges: Vec<(usize, usize, usize)> = graph
        .edges
        .iter()
        .enumerate()
        .filter_map(|(e, edge)| {
            let from = at(pos_of, *index.get(&edge.from)?, 0);
            let to = at(pos_of, *index.get(&edge.to)?, 0);
            (from != to).then_some((e, from, to))
        })
        .collect();
    edges.sort_by_key(|&(e, from, to)| (from, to, e));
    edges
}

const WHITE: u8 = 0;
const GRAY: u8 = 1;
const BLACK: u8 = 2;

/// The edge indexes the depth-first search reverses: those that lead back to a node still on
/// the stack. Roots and children are taken in sort order. Sorted.
fn break_cycles(succ: &[Vec<(usize, usize)>]) -> Vec<usize> {
    let n = succ.len();
    let mut color = vec![WHITE; n];
    let mut reversed: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..n {
        if at(&color, root, BLACK) != WHITE {
            continue;
        }
        put(&mut color, root, GRAY);
        stack.push((root, 0));
        while let Some(&(u, next)) = stack.last() {
            let step = succ.get(u).and_then(|list| list.get(next)).copied();
            let Some((v, edge)) = step else {
                put(&mut color, u, BLACK);
                stack.pop();
                continue;
            };
            if let Some(top) = stack.last_mut() {
                top.1 = next + 1;
            }
            match at(&color, v, BLACK) {
                WHITE => {
                    put(&mut color, v, GRAY);
                    stack.push((v, 0));
                }
                GRAY => reversed.push(edge),
                _ => {}
            }
        }
    }
    reversed.sort_unstable();
    reversed
}

/// The lowest layer each node may take: 1 for everything but the Ingress placeholder when
/// Ingresses could not be read, 0 otherwise.
fn layer_floors(graph: &TopologyGraph, order: &[usize]) -> Vec<usize> {
    let holds_layer_zero = graph.missing.iter().any(|m| m.kind == INGRESS);
    order
        .iter()
        .map(|i| {
            let placeholder = graph
                .nodes
                .get(*i)
                .is_some_and(|node| node.kind == NodeKind::Placeholder);
            usize::from(holds_layer_zero && !placeholder)
        })
        .collect()
}

/// Successor and predecessor lists of the acyclic graph (reversed edges turned round), over
/// positions, each list in the order of the sorted edges.
type Adjacency = Vec<Vec<usize>>;

fn dag(edges: &[(usize, usize, usize)], reversed: &[usize], n: usize) -> (Adjacency, Adjacency) {
    let mut succ: Adjacency = vec![Vec::new(); n];
    let mut pred: Adjacency = vec![Vec::new(); n];
    for &(edge, from, to) in edges {
        let (a, b) = if reversed.binary_search(&edge).is_ok() {
            (to, from)
        } else {
            (from, to)
        };
        if let Some(list) = succ.get_mut(a) {
            list.push(b);
        }
        if let Some(list) = pred.get_mut(b) {
            list.push(a);
        }
    }
    (succ, pred)
}

/// The layer of each position: the longest path to it from a source, at least its floor. Kahn's
/// algorithm with a queue seeded and refilled in sort order.
fn longest_path(succ: &[Vec<usize>], floor: &[usize]) -> Vec<usize> {
    let n = succ.len();
    let mut indegree = vec![0_usize; n];
    for list in succ {
        for v in list {
            if let Some(d) = indegree.get_mut(*v) {
                *d += 1;
            }
        }
    }
    let mut layer: Vec<usize> = (0..n).map(|p| at(floor, p, 0)).collect();
    let mut queue: VecDeque<usize> = (0..n).filter(|p| at(&indegree, *p, 1) == 0).collect();
    while let Some(u) = queue.pop_front() {
        let below = at(&layer, u, 0).saturating_add(1);
        for v in succ.get(u).map_or(&[][..], Vec::as_slice) {
            if at(&layer, *v, 0) < below {
                put(&mut layer, *v, below);
            }
            if let Some(d) = indegree.get_mut(*v) {
                *d = d.saturating_sub(1);
                if *d == 0 {
                    queue.push_back(*v);
                }
            }
        }
    }
    layer
}

/// The row of each position after the barycenter sweeps. Within a layer rows are 0, 1, 2, ...
fn order_layers(layer: &[usize], succ: &Adjacency, pred: &Adjacency, last: &[bool]) -> Vec<usize> {
    let depth = layer.iter().max().map_or(0, |m| m + 1);
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); depth];
    for (p, l) in layer.iter().enumerate() {
        if let Some(list) = members.get_mut(*l) {
            list.push(p);
        }
    }
    let mut row = vec![0_usize; layer.len()];
    for list in &members {
        for (r, p) in list.iter().enumerate() {
            put(&mut row, *p, r);
        }
    }
    for sweep in 0..SWEEPS {
        let down = sweep % 2 == 0;
        let layers: Vec<usize> = if down {
            (1..depth).collect()
        } else {
            (0..depth.saturating_sub(1)).rev().collect()
        };
        for l in layers {
            let neighbours = if down { pred } else { succ };
            if let Some(list) = members.get_mut(l) {
                sort_layer(list, neighbours, &mut row);
            }
        }
    }
    // A stand-in box has no links, so no barycenter places it: it goes directly under the first
    // node of its layer, as the mock draws "+ N more objects" under its one Ingress. (At the
    // foot of a long first layer it would be off screen.)
    for list in &mut members {
        let (boxes, real): (Vec<usize>, Vec<usize>) =
            list.iter().copied().partition(|p| at(last, *p, false));
        let mut real = real;
        real.sort_by_key(|p| at(&row, *p, 0));
        let mut ordered: Vec<usize> = real.iter().take(1).copied().collect();
        ordered.extend(boxes);
        ordered.extend(real.iter().skip(1).copied());
        *list = ordered;
        for (r, p) in list.iter().enumerate() {
            put(&mut row, *p, r);
        }
    }
    row
}

/// Which positions are stand-in boxes (placeholders), to be kept below the rest of their layer.
fn placeholders_last(graph: &TopologyGraph, order: &[usize]) -> Vec<bool> {
    order
        .iter()
        .map(|i| {
            graph
                .nodes
                .get(*i)
                .is_some_and(|node| node.kind == NodeKind::Placeholder)
        })
        .collect()
}

/// Sorts one layer by the barycenter of each member's neighbours' rows and writes the new rows.
/// A member with no neighbour keeps its row as its barycenter.
fn sort_layer(list: &mut [usize], neighbours: &Adjacency, row: &mut [usize]) {
    let mut keyed: Vec<(u64, u64, usize, usize)> = list
        .iter()
        .map(|p| {
            let rows: Vec<usize> = neighbours
                .get(*p)
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|q| at(row, *q, 0))
                .collect();
            let (sum, count) = if rows.is_empty() {
                (wide(at(row, *p, 0)), 1)
            } else {
                (rows.iter().map(|r| wide(*r)).sum(), wide(rows.len()))
            };
            (sum, count, at(row, *p, 0), *p)
        })
        .collect();
    keyed.sort_by(|a, b| {
        // sum_a / count_a against sum_b / count_b, by cross-multiplication (integers only).
        (a.0 * b.1)
            .cmp(&(b.0 * a.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    for (r, (_, _, _, p)) in keyed.iter().enumerate() {
        put(row, *p, r);
    }
    for (slot, (_, _, _, p)) in list.iter_mut().zip(&keyed) {
        *slot = *p;
    }
}
