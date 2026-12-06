//! Layout tests. The tiny graphs have their layers and rows worked out by hand in the test's
//! comment (`derived` from the algorithm's definition in `docs/plans/wave-6.md`: longest-path
//! layers, depth-first cycle breaking in sort order, barycenter ordering with ties by previous
//! position). The random tests are seeded loops, not `proptest`: `proptest` is not in
//! `Cargo.lock`, and the plan allows it only if it already is.

use super::{build_graph, layout};
use kubecortex_core::{
    EdgeSource, EdgeStyle, MissingNode, NamespaceScope, NodeId, NodeKind, QueryErrorKind,
    Readiness, Tone, TopologyEdge, TopologyGraph, TopologyInputs, TopologyLayout, TopologyNode,
    WorkloadKind,
};
use std::collections::BTreeMap;

fn node(kind: NodeKind, name: &str) -> TopologyNode {
    TopologyNode {
        id: NodeId(format!("{kind:?}/t/{name}")),
        kind,
        namespace: Some("t".to_owned()),
        name: name.to_owned(),
        port: None,
        readiness: Readiness::NotChecked,
        tone: Tone::Ok,
        lines: None,
    }
}

fn edge(from: &TopologyNode, to: &TopologyNode) -> TopologyEdge {
    TopologyEdge {
        from: from.id.clone(),
        to: to.id.clone(),
        source: EdgeSource::EnvHost {
            var: "V".to_owned(),
        },
        why: format!("{} to {}", from.id.0, to.id.0),
        style: EdgeStyle::Plain,
    }
}

/// A graph of Deployments named by `names` with edges by index pairs, in the given order.
fn graph(names: &[&str], edges: &[(usize, usize)]) -> TopologyGraph {
    let nodes: Vec<TopologyNode> = names
        .iter()
        .map(|n| node(NodeKind::Deployment, n))
        .collect();
    let edges = edges
        .iter()
        .filter_map(|(a, b)| Some(edge(nodes.get(*a)?, nodes.get(*b)?)))
        .collect();
    TopologyGraph {
        nodes,
        edges,
        ..TopologyGraph::default()
    }
}

/// (name, layer, row) of every node, by name.
fn cells(g: &TopologyGraph, l: &TopologyLayout) -> Vec<(String, u16, u16)> {
    let by_id: BTreeMap<&NodeId, &str> = g.nodes.iter().map(|n| (&n.id, n.name.as_str())).collect();
    let mut out: Vec<(String, u16, u16)> = l
        .placed
        .iter()
        .map(|p| {
            (
                by_id.get(&p.node).copied().unwrap_or("?").to_owned(),
                p.layer,
                p.row,
            )
        })
        .collect();
    out.sort();
    out
}

fn c(name: &str, layer: u16, row: u16) -> (String, u16, u16) {
    (name.to_owned(), layer, row)
}

#[test]
fn a_chain_has_one_node_per_layer() {
    // derived: a to b to c. a has no predecessor: layer 0. b is one layer after a: 1. c: 2.
    // Each layer holds one node: row 0. Layers 3, rows 1. No edge is reversed.
    let g = graph(&["a", "b", "c"], &[(0, 1), (1, 2)]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 1, 0), c("c", 2, 0)]);
    assert_eq!((l.layers, l.rows), (3, 1));
    assert_eq!(l.reversed_edges, Vec::<u32>::new());
}

#[test]
fn a_long_edge_does_not_shorten_the_longest_path() {
    // derived: a to b, b to c and a to c. Longest path to c is a, b, c: layer 2 (not 1).
    let g = graph(&["a", "b", "c"], &[(0, 1), (1, 2), (0, 2)]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 1, 0), c("c", 2, 0)]);
}

#[test]
fn a_diamond_has_two_nodes_in_the_middle_layer() {
    // derived: a to b, a to c, b to d, c to d. Layers: a 0, b and c 1, d 2 (longest path).
    // Layer 1 starts in sort order b (row 0), c (row 1). Down sweep: b's predecessors are {a at
    // row 0}: barycenter 0; c's the same: 0. Equal by cross-multiplication (0*1 = 0*1), so the
    // tie goes to the previous row: b 0, c 1. d has one node: row 0. The up sweep, with
    // successors b {d at 0} and c {d at 0}, ties again and keeps b 0, c 1. Layers 3, rows 2.
    let g = graph(&["a", "b", "c", "d"], &[(0, 1), (0, 2), (1, 3), (2, 3)]);
    let l = layout(&g);
    assert_eq!(
        cells(&g, &l),
        [c("a", 0, 0), c("b", 1, 0), c("c", 1, 1), c("d", 2, 0)]
    );
    assert_eq!((l.layers, l.rows), (3, 2));
}

#[test]
fn a_crossing_is_uncrossed_by_the_down_sweep() {
    // derived: a to d and b to c, with a and b in layer 0 (rows 0, 1) and c, d in layer 1.
    // Layer 1 starts c (row 0), d (row 1) in sort order. Down sweep: c's predecessor b is at
    // row 1: barycenter 1; d's predecessor a is at row 0: barycenter 0. d sorts first: d row 0,
    // c row 1. The up sweep: a's successor d is at row 0: 0; b's successor c at row 1: 1. a, b
    // keep rows 0, 1.
    let g = graph(&["a", "b", "c", "d"], &[(0, 3), (1, 2)]);
    let l = layout(&g);
    assert_eq!(
        cells(&g, &l),
        [c("a", 0, 0), c("b", 0, 1), c("c", 1, 1), c("d", 1, 0)]
    );
}

#[test]
fn a_two_node_cycle_reverses_one_edge() {
    // derived: edges 0: a to b and 1: b to a. The depth-first search starts at the first node
    // in sort order, a; it takes edge 0 to b (white); from b, edge 1 leads to a, which is gray
    // (on the stack): a back edge, reversed. Without it a is layer 0 and b is layer 1.
    let g = graph(&["a", "b"], &[(0, 1), (1, 0)]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 1, 0)]);
    assert_eq!(l.reversed_edges, [1]);
}

#[test]
fn the_reversed_edge_does_not_depend_on_the_order_of_the_edges() {
    // derived: the same cycle with the edges listed the other way round: edge 0 is b to a,
    // edge 1 is a to b. The search is by node sort order and the edges by (from, to), not by
    // list order, so it still starts at a, takes a to b, and finds b to a (now edge 0) leading
    // back. Layers are the same; the reversed index follows the edge: 0.
    let g = graph(&["a", "b"], &[(1, 0), (0, 1)]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 1, 0)]);
    assert_eq!(l.reversed_edges, [0]);
}

#[test]
fn a_three_node_cycle_is_a_chain_with_its_closing_edge_reversed() {
    // derived: a to b, b to c, c to a. Search: a, b, c; c's edge to a finds a gray: reversed
    // (index 2). Layers by the remaining chain: a 0, b 1, c 2.
    let g = graph(&["a", "b", "c"], &[(0, 1), (1, 2), (2, 0)]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 1, 0), c("c", 2, 0)]);
    assert_eq!(l.reversed_edges, [2]);
}

#[test]
fn two_unconnected_nodes_share_layer_zero() {
    // derived: no edges, so both nodes are sources: layer 0. They keep sort order as rows:
    // a row 0, b row 1. Layers 1, rows 2.
    let g = graph(&["a", "b"], &[]);
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 0), c("b", 0, 1)]);
    assert_eq!((l.layers, l.rows), (1, 2));
}

#[test]
fn nodes_start_in_kind_rank_order() {
    // derived from the plan ("sort nodes by (kind rank, namespace, name)"): a Service ranks
    // before a Deployment whatever the names, so with no edges the Service z is row 0 and the
    // Deployment a is row 1.
    let nodes = vec![
        node(NodeKind::Deployment, "a"),
        node(NodeKind::Service, "z"),
    ];
    let g = TopologyGraph {
        nodes,
        ..TopologyGraph::default()
    };
    let l = layout(&g);
    assert_eq!(cells(&g, &l), [c("a", 0, 1), c("z", 0, 0)]);
}

#[test]
fn an_empty_graph_has_no_layers() {
    // derived: nothing to place: 0 layers, 0 rows.
    let l = layout(&TopologyGraph::default());
    assert_eq!((l.layers, l.rows, l.placed.len()), (0, 0, 0));
}

#[test]
fn unreadable_ingresses_keep_layer_zero_for_their_placeholder() {
    // derived from the plan ("a dashed placeholder where the kind would sit") and the mock's
    // partial state (the dashed box stands at the left, the Services after it): with an Ingress
    // placeholder the placeholder is layer 0 and every other node starts at layer 1.
    let mut g = graph(&["a"], &[]);
    let placeholder = TopologyNode {
        id: NodeId("Placeholder//Ingress".to_owned()),
        kind: NodeKind::Placeholder,
        namespace: None,
        name: "Ingresses: not readable".to_owned(),
        port: None,
        readiness: Readiness::NotChecked,
        tone: Tone::Idle,
        lines: None,
    };
    g.missing = vec![MissingNode {
        kind: "Ingress".to_owned(),
        why: QueryErrorKind::Forbidden,
        node: placeholder.id.clone(),
    }];
    g.nodes.push(placeholder);
    let l = layout(&g);
    let by_name: BTreeMap<String, (u16, u16)> = g
        .nodes
        .iter()
        .zip(&l.placed)
        .map(|(n, p)| (n.name.clone(), (p.layer, p.row)))
        .collect();
    assert_eq!(by_name.get("Ingresses: not readable"), Some(&(0, 0)));
    assert_eq!(by_name.get("a"), Some(&(1, 0)));
    assert_eq!(l.layers, 2);
}

#[test]
fn a_very_long_chain_does_not_overflow_the_stack() {
    // derived from rule D5 (iterative graph code): a chain of 100,000 nodes would exhaust the
    // stack of a recursive depth-first search. Layers are the position in the chain.
    let n = 100_000;
    let names: Vec<String> = (0..n).map(|i| format!("n{i:06}")).collect();
    let nodes: Vec<TopologyNode> = names
        .iter()
        .map(|name| node(NodeKind::Deployment, name))
        .collect();
    let edges = nodes
        .windows(2)
        .filter_map(|w| Some(edge(w.first()?, w.get(1)?)))
        .collect();
    let g = TopologyGraph {
        nodes,
        edges,
        ..TopologyGraph::default()
    };
    let l = layout(&g);
    assert_eq!(
        l.layers,
        u16::MAX,
        "layers saturate at u16::MAX instead of wrapping"
    );
    assert_eq!(l.placed.len(), n);
}

// ---- seeded random tests ----

/// xorshift64*: a small deterministic generator, so the tests need no crate.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n.max(1)).unwrap_or(1)).unwrap_or(0)
    }

    /// Fisher-Yates.
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

/// A random graph of `n` nodes of mixed kinds and about `n * 2` distinct edges, cycles and
/// parallel directions included.
fn random_graph(rng: &mut Rng, n: usize) -> TopologyGraph {
    let kinds = [
        NodeKind::Ingress,
        NodeKind::Service,
        NodeKind::Deployment,
        NodeKind::StatefulSet,
    ];
    let nodes: Vec<TopologyNode> = (0..n)
        .map(|i| node(kinds[rng.below(kinds.len())], &format!("n{i:03}")))
        .collect();
    let mut pairs = std::collections::BTreeSet::new();
    for _ in 0..n * 2 {
        let (a, b) = (rng.below(n), rng.below(n));
        if a != b {
            pairs.insert((a, b));
        }
    }
    let edges = pairs
        .into_iter()
        .filter_map(|(a, b)| Some(edge(nodes.get(a)?, nodes.get(b)?)))
        .collect();
    TopologyGraph {
        nodes,
        edges,
        ..TopologyGraph::default()
    }
}

fn by_id(g: &TopologyGraph, l: &TopologyLayout) -> BTreeMap<NodeId, (u16, u16)> {
    assert_eq!(g.nodes.len(), l.placed.len());
    l.placed
        .iter()
        .map(|p| (p.node.clone(), (p.layer, p.row)))
        .collect()
}

#[test]
fn a_random_150_node_graph_lays_out_with_every_edge_pointing_forward() {
    // derived from the definition: after cycle breaking every edge goes from a lower layer to a
    // higher one, except edges the layout reports as reversed, which go the other way. Every
    // node has exactly one cell, rows are unique within a layer and gap-free from 0, and
    // `layers`/`rows` are the maxima. 40 seeds, 150 nodes each, about 300 edges (cycles
    // included).
    for seed in 1..=40_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let g = random_graph(&mut rng, 150);
        let l = layout(&g);
        let cell = by_id(&g, &l);
        assert_eq!(cell.len(), 150, "seed {seed}");
        for (i, e) in g.edges.iter().enumerate() {
            let (from, to) = (cell[&e.from], cell[&e.to]);
            let reversed = l.reversed_edges.contains(&u32::try_from(i).unwrap());
            if reversed {
                assert!(
                    to.0 < from.0,
                    "seed {seed}: reversed edge {i} must point back"
                );
            } else {
                assert!(from.0 < to.0, "seed {seed}: edge {i} must point forward");
            }
        }
        let mut rows_per_layer: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
        for (layer, row) in cell.values() {
            rows_per_layer.entry(*layer).or_default().push(*row);
        }
        for rows in rows_per_layer.values_mut() {
            rows.sort_unstable();
            let expected: Vec<u16> = (0..u16::try_from(rows.len()).unwrap()).collect();
            assert_eq!(*rows, expected, "seed {seed}: rows are 0, 1, 2, ...");
        }
        assert_eq!(usize::from(l.layers), rows_per_layer.len(), "seed {seed}");
        let widest = rows_per_layer.values().map(Vec::len).max().unwrap_or(0);
        assert_eq!(usize::from(l.rows), widest, "seed {seed}");
    }
}

#[test]
fn shuffled_nodes_and_edges_lay_out_identically() {
    // derived from rule A7 (same input, same output, whatever the order): the layout sorts
    // nodes by key and edges by position, so listing them in another order moves no cell and
    // reverses the same edges (compared by what the edge connects, since indexes follow the
    // list). 40 seeds, 60 nodes each, 5 shuffles each.
    for seed in 1..=40_u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
        let g = random_graph(&mut rng, 60);
        let base = layout(&g);
        let base_cells = by_id(&g, &base);
        let reversed = |g: &TopologyGraph, l: &TopologyLayout| -> Vec<(NodeId, NodeId)> {
            let mut r: Vec<(NodeId, NodeId)> = l
                .reversed_edges
                .iter()
                .filter_map(|i| g.edges.get(usize::try_from(*i).ok()?))
                .map(|e| (e.from.clone(), e.to.clone()))
                .collect();
            r.sort();
            r
        };
        let base_reversed = reversed(&g, &base);
        for _ in 0..5 {
            let mut shuffled = g.clone();
            rng.shuffle(&mut shuffled.nodes);
            rng.shuffle(&mut shuffled.edges);
            let l = layout(&shuffled);
            assert_eq!(by_id(&shuffled, &l), base_cells, "seed {seed}");
            assert_eq!(reversed(&shuffled, &l), base_reversed, "seed {seed}");
        }
    }
}

/// Random inputs: Services, Deployments, `StatefulSets` with selectors, env hosts naming one
/// another, external hosts and a few unready workloads, over 3 namespaces.
fn random_inputs(rng: &mut Rng, size: usize) -> TopologyInputs {
    use super::tests_graph::{endpoints, env, service, workload};
    let namespaces = ["a", "b", "c"];
    let mut inputs = TopologyInputs::default();
    for i in 0..size {
        let ns = namespaces[rng.below(3)];
        let app = format!("app{i}");
        inputs.services.push(service(ns, &app, &[("app", &app)]));
        let desired = u32::try_from(1 + rng.below(3)).unwrap_or(1);
        let ready =
            u32::try_from(rng.below(usize::try_from(desired).unwrap_or(1) + 1)).unwrap_or(0);
        inputs.endpoints.push(endpoints(ns, &app, ready, desired));
        let target = rng.below(size);
        let mut hosts = vec![env(
            "NEXT_URL",
            &format!("app{target}.{}.svc", namespaces[rng.below(3)]),
            None,
        )];
        if rng.below(4) == 0 {
            hosts.push(env("DB_HOST", "db.example.com", Some(5432)));
        }
        let kind = if rng.below(5) == 0 {
            WorkloadKind::StatefulSet
        } else {
            WorkloadKind::Deployment
        };
        inputs.workloads.push(workload(
            kind,
            ns,
            &app,
            &[("app", &app)],
            (ready, desired),
            hosts,
        ));
    }
    inputs
}

#[test]
fn shuffled_inputs_give_the_identical_view() {
    // derived from rule A7: `build_graph` sorts nodes and edges and `layout` is deterministic,
    // so any order of the same inputs gives a byte-identical outcome (nodes, edges, cap notice,
    // layout, reversed edges). 40 seeds, 5 shuffles each, sizes up to 90 objects of each kind
    // so that some seeds pass the cap.
    for seed in 1..=40_u64 {
        let mut rng = Rng(seed.wrapping_mul(0xA076_1D64_78BD_642F) | 1);
        let size = 10 + rng.below(81);
        let inputs = random_inputs(&mut rng, size);
        let scope = if seed % 2 == 0 {
            NamespaceScope::All
        } else {
            NamespaceScope::One("a".to_owned())
        };
        let base = super::topology_view(&inputs, &scope);
        for _ in 0..5 {
            let mut shuffled = inputs.clone();
            rng.shuffle(&mut shuffled.services);
            rng.shuffle(&mut shuffled.workloads);
            rng.shuffle(&mut shuffled.endpoints);
            for w in &mut shuffled.workloads {
                rng.shuffle(&mut w.env_hosts);
            }
            assert_eq!(super::topology_view(&shuffled, &scope), base, "seed {seed}");
        }
    }
}

#[test]
fn a_capped_random_graph_still_lays_out_within_the_cap() {
    // derived from the cap rule and rule D5: 200 services and 200 workloads (400 objects plus
    // external hosts) are capped to 150 nodes, and the capped graph lays out with a cell for
    // each kept node.
    let mut rng = Rng(7);
    let inputs = random_inputs(&mut rng, 200);
    let g = build_graph(&inputs, &NamespaceScope::All);
    // 150 kept nodes plus the `+ N more objects` placeholder.
    assert_eq!(g.nodes.len(), 151);
    assert!(g.cap.is_some());
    let l = layout(&g);
    assert_eq!(l.placed.len(), 151);
}

#[test]
fn a_stand_in_box_sits_under_the_first_node_of_its_layer_not_at_the_foot() {
    // derived from the mock's capped state: the one Ingress is in layer 0 at `r:1` and the
    // "+ N more objects" box at `translate(TOPO_L, 24+2*TOPO_ROW)`, directly under it. With a
    // long layer 0 the box must stay near the top: here five unlinked Deployments a..e (layer 0,
    // rows 0..4 in sort order, no edges so no barycenter moves them) and a placeholder. The
    // placeholder takes row 1 and b..e shift down one: a 0, box 1, b 2, c 3, d 4, e 5.
    let mut g = graph(&["a", "b", "c", "d", "e"], &[]);
    g.nodes.push(TopologyNode {
        id: NodeId("Placeholder//more".to_owned()),
        kind: NodeKind::Placeholder,
        namespace: None,
        name: "+ 9 more objects".to_owned(),
        port: None,
        readiness: Readiness::NotChecked,
        tone: Tone::Idle,
        lines: None,
    });
    let l = layout(&g);
    let mut got = cells(&g, &l);
    got.sort_by_key(|(_, layer, row)| (*layer, *row));
    let want: Vec<(String, u16, u16)> = [
        ("a", 0, 0),
        ("+ 9 more objects", 0, 1),
        ("b", 0, 2),
        ("c", 0, 3),
        ("d", 0, 4),
        ("e", 0, 5),
    ]
    .iter()
    .map(|(n, l, r)| ((*n).to_owned(), *l, *r))
    .collect();
    assert_eq!(got, want);
    assert_eq!((l.layers, l.rows), (1, 6));
}
