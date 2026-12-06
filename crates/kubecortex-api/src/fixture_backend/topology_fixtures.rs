//! Topology fixtures. Two kinds, both fictional (rule E7), provenance the mock's `TOPO` data
//! and its states (`design/mock/index.html`, read 2026-11-29):
//!
//! - **Inputs** (`inputs_*`): what `watch_topology_inputs` delivers, for task H3 to build graphs
//!   from and for the demo backend to serve.
//! - **Views** (`view_*`): hand-built [`TopologyView`]s (graph and integer layout) in the shapes
//!   the mock draws, so task H4 can paint every state before H3's engine exists. They are
//!   written by hand from the mock's node and edge lists, never produced by `topology_view`.

use kubecortex_core::{
    CapNotice, CardLines, EdgeSource, EdgeStyle, EndpointsInput, EnvHostRef, HiddenCount,
    IngressBackend, IngressInput, IngressRule, MissingKind, MissingNode, NodeId, NodeKind, Placed,
    PortRef, QueryErrorKind, Readiness, ServiceInput, TOPOLOGY_NODE_CAP, Tone, TopologyEdge,
    TopologyGraph, TopologyInputs, TopologyLayout, TopologyNode, TopologySummary, TopologyView,
    WorkloadInput, WorkloadKind,
};
use std::collections::BTreeMap;

fn labels(app: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("app".to_owned(), app.to_owned())])
}

fn service(ns: &str, name: &str, port: u16) -> ServiceInput {
    ServiceInput {
        namespace: ns.to_owned(),
        name: name.to_owned(),
        selector: labels(name),
        ports: vec![port],
    }
}

fn workload(
    kind: WorkloadKind,
    ns: &str,
    name: &str,
    desired: u32,
    ready: u32,
    env_hosts: Vec<EnvHostRef>,
) -> WorkloadInput {
    WorkloadInput {
        kind,
        namespace: ns.to_owned(),
        name: name.to_owned(),
        pod_labels: labels(name),
        env_hosts,
        desired,
        ready,
    }
}

fn env(var: &str, host: &str, port: Option<u16>) -> EnvHostRef {
    EnvHostRef {
        var: var.to_owned(),
        host: host.to_owned(),
        port,
    }
}

fn endpoints(ns: &str, service: &str, ready: u32, total: u32) -> EndpointsInput {
    EndpointsInput {
        namespace: ns.to_owned(),
        service: service.to_owned(),
        ready,
        total,
    }
}

/// The mock's eight nodes plus 404 more objects in a `batch` namespace (60 Ingresses with no
/// rule, 130 Services, 200 Deployments, 10 `StatefulSets` and 4 `DaemonSets`, all ready), 412 in
/// all: what the engine's cap makes of a big cluster, for the capped state drawn from the
/// engine's own output rather than a hand-built view.
pub fn inputs_capped() -> TopologyInputs {
    let mut inputs = inputs_ok();
    for i in 0..60 {
        inputs.ingresses.push(IngressInput {
            namespace: "batch".to_owned(),
            name: format!("edge-{i:03}"),
            rules: Vec::new(),
            default_backend: None,
        });
    }
    for i in 0..130 {
        inputs
            .services
            .push(service("batch", &format!("svc-{i:03}"), 8080));
    }
    let sets = [
        (WorkloadKind::Deployment, 200, "worker"),
        (WorkloadKind::StatefulSet, 10, "store"),
        (WorkloadKind::DaemonSet, 4, "agent"),
    ];
    for (kind, count, base) in sets {
        for i in 0..count {
            inputs.workloads.push(workload(
                kind,
                "batch",
                &format!("{base}-{i:03}"),
                2,
                2,
                Vec::new(),
            ));
        }
    }
    inputs
}

/// The mock's eight nodes: Ingress `shop.example.com` to `checkout-api`, which calls
/// `fraud-score` (1 of 2) and `payments-gateway` (1 of 3), which names `ledger-db.example.com`.
pub fn inputs_ok() -> TopologyInputs {
    TopologyInputs {
        ingresses: vec![IngressInput {
            namespace: "checkout".to_owned(),
            // Named after its host, as the mock names the node.
            name: "shop.example.com".to_owned(),
            rules: vec![IngressRule {
                host: Some("shop.example.com".to_owned()),
                path: "/".to_owned(),
                backend: IngressBackend::Service {
                    name: "checkout-api".to_owned(),
                    port: Some(PortRef::Number(80)),
                },
            }],
            default_backend: None,
        }],
        services: vec![
            service("checkout", "checkout-api", 80),
            service("payments", "fraud-score", 8080),
            service("payments", "payments-gateway", 8080),
        ],
        workloads: vec![
            workload(
                WorkloadKind::Deployment,
                "checkout",
                "checkout-api",
                2,
                2,
                vec![
                    env("FRAUD_SCORE_URL", "fraud-score.payments.svc", None),
                    env("PAYMENTS_URL", "payments-gateway.payments.svc", None),
                ],
            ),
            workload(
                WorkloadKind::StatefulSet,
                "payments",
                "fraud-score",
                2,
                1,
                vec![],
            ),
            workload(
                WorkloadKind::Deployment,
                "payments",
                "payments-gateway",
                3,
                1,
                vec![env("LEDGER_DB_HOST", "ledger-db.example.com", Some(5432))],
            ),
        ],
        endpoints: vec![
            endpoints("checkout", "checkout-api", 2, 2),
            endpoints("payments", "fraud-score", 1, 2),
            endpoints("payments", "payments-gateway", 1, 3),
        ],
        missing: Vec::new(),
        pending: Vec::new(),
    }
}

/// The mock's "partial": Ingresses are forbidden, everything else is readable.
pub fn inputs_ingresses_forbidden() -> TopologyInputs {
    let mut inputs = inputs_ok();
    inputs.ingresses.clear();
    inputs.missing = vec![MissingKind {
        kind: "Ingress".to_owned(),
        why: QueryErrorKind::Forbidden,
    }];
    inputs
}

/// The mock's "empty": every kind listed, none holds a workload.
pub fn inputs_empty() -> TopologyInputs {
    TopologyInputs::default()
}

/// The mock's "workloads forbidden": no workload kind could be listed.
pub fn inputs_workloads_forbidden() -> TopologyInputs {
    TopologyInputs {
        missing: ["Deployment", "StatefulSet", "DaemonSet"]
            .iter()
            .map(|kind| MissingKind {
                kind: (*kind).to_owned(),
                why: QueryErrorKind::Forbidden,
            })
            .collect(),
        ..TopologyInputs::default()
    }
}

/// 412 objects (60 Ingresses, 150 Services, 150 Deployments, 20 `StatefulSets`, 32 `DaemonSets`),
/// the mock's "capped" size. Every tenth workload has fewer ready than desired.
pub fn inputs_412() -> TopologyInputs {
    let mut inputs = TopologyInputs::default();
    for i in 0..60 {
        inputs.ingresses.push(IngressInput {
            namespace: format!("tenant-{}", i % 12),
            name: format!("site-{i}"),
            rules: vec![IngressRule {
                host: Some(format!("site-{i}.example.com")),
                path: "/".to_owned(),
                backend: IngressBackend::Service {
                    name: format!("app-{i}"),
                    port: Some(PortRef::Number(80)),
                },
            }],
            default_backend: None,
        });
    }
    for i in 0..150 {
        let ns = format!("tenant-{}", i % 12);
        inputs.services.push(service(&ns, &format!("app-{i}"), 80));
        let ready = if i % 10 == 0 { 1 } else { 2 };
        inputs
            .endpoints
            .push(endpoints(&ns, &format!("app-{i}"), ready, 2));
        inputs.workloads.push(workload(
            WorkloadKind::Deployment,
            &ns,
            &format!("app-{i}"),
            2,
            ready,
            Vec::new(),
        ));
    }
    for i in 0..20 {
        inputs.workloads.push(workload(
            WorkloadKind::StatefulSet,
            &format!("tenant-{}", i % 12),
            &format!("db-{i}"),
            1,
            1,
            Vec::new(),
        ));
    }
    for i in 0..32 {
        inputs.workloads.push(workload(
            WorkloadKind::DaemonSet,
            "kube-system",
            &format!("agent-{i}"),
            4,
            4,
            Vec::new(),
        ));
    }
    inputs
}

/// Two Deployments that call each other's Service: a cycle the layout must break.
pub fn inputs_cycle() -> TopologyInputs {
    TopologyInputs {
        services: vec![service("loop", "ping", 80), service("loop", "pong", 80)],
        workloads: vec![
            workload(
                WorkloadKind::Deployment,
                "loop",
                "ping",
                1,
                1,
                vec![env("PONG_URL", "pong.loop.svc", Some(80))],
            ),
            workload(
                WorkloadKind::Deployment,
                "loop",
                "pong",
                1,
                1,
                vec![env("PING_URL", "ping.loop.svc", Some(80))],
            ),
        ],
        endpoints: vec![
            endpoints("loop", "ping", 1, 1),
            endpoints("loop", "pong", 1, 1),
        ],
        ..TopologyInputs::default()
    }
}

// ---- hand-built views ----

fn node(
    id: &str,
    kind: NodeKind,
    ns: Option<&str>,
    name: &str,
    readiness: Readiness,
    tone: Tone,
    port: Option<u16>,
) -> TopologyNode {
    TopologyNode {
        id: NodeId(id.to_owned()),
        kind,
        namespace: ns.map(str::to_owned),
        name: name.to_owned(),
        port,
        readiness,
        tone,
        lines: None,
    }
}

fn counts(ready: u32, total: u32) -> Readiness {
    Readiness::Counts { ready, total }
}

fn edge(from: &str, to: &str, source: EdgeSource, why: &str, style: EdgeStyle) -> TopologyEdge {
    TopologyEdge {
        from: NodeId(from.to_owned()),
        to: NodeId(to.to_owned()),
        source,
        why: why.to_owned(),
        style,
    }
}

fn selector(app: &str) -> EdgeSource {
    EdgeSource::ServiceSelector {
        selector: labels(app),
    }
}

fn env_source(var: &str) -> EdgeSource {
    EdgeSource::EnvHost {
        var: var.to_owned(),
    }
}

fn placed(id: &str, layer: u16, row: u16) -> Placed {
    Placed {
        node: NodeId(id.to_owned()),
        layer,
        row,
    }
}

/// The mock's "ok" graph with the mock's layers and rows.
fn ok_nodes() -> Vec<TopologyNode> {
    vec![
        node(
            "ing",
            NodeKind::Ingress,
            Some("checkout"),
            "shop.example.com",
            Readiness::NotChecked,
            Tone::Ok,
            None,
        ),
        node(
            "svc-co",
            NodeKind::Service,
            Some("checkout"),
            "checkout-api",
            counts(2, 2),
            Tone::Ok,
            None,
        ),
        node(
            "dep-co",
            NodeKind::Deployment,
            Some("checkout"),
            "checkout-api",
            counts(2, 2),
            Tone::Ok,
            None,
        ),
        node(
            "svc-fs",
            NodeKind::Service,
            Some("payments"),
            "fraud-score",
            counts(1, 2),
            Tone::Warn,
            None,
        ),
        node(
            "svc-pg",
            NodeKind::Service,
            Some("payments"),
            "payments-gateway",
            counts(1, 3),
            Tone::Bad,
            None,
        ),
        node(
            "sts-fs",
            NodeKind::StatefulSet,
            Some("payments"),
            "fraud-score",
            counts(1, 2),
            Tone::Warn,
            None,
        ),
        node(
            "dep-pg",
            NodeKind::Deployment,
            Some("payments"),
            "payments-gateway",
            counts(1, 3),
            Tone::Bad,
            None,
        ),
        node(
            "ext",
            NodeKind::ExternalHost,
            None,
            "ledger-db.example.com",
            Readiness::NotChecked,
            Tone::Idle,
            Some(5432),
        ),
    ]
}

fn ok_edges() -> Vec<TopologyEdge> {
    vec![
        edge(
            "ing",
            "svc-co",
            EdgeSource::IngressRule {
                host: Some("shop.example.com".to_owned()),
                path: "/".to_owned(),
            },
            "Ingress rule: shop.example.com / sends to Service checkout-api, port 80",
            EdgeStyle::Plain,
        ),
        edge(
            "svc-co",
            "dep-co",
            selector("checkout-api"),
            "Service selector app=checkout-api matches Deployment checkout-api",
            EdgeStyle::Plain,
        ),
        edge(
            "dep-co",
            "svc-fs",
            env_source("FRAUD_SCORE_URL"),
            "env FRAUD_SCORE_URL on Deployment checkout-api names fraud-score.payments.svc",
            EdgeStyle::Plain,
        ),
        edge(
            "dep-co",
            "svc-pg",
            env_source("PAYMENTS_URL"),
            "env PAYMENTS_URL on Deployment checkout-api names payments-gateway.payments.svc",
            EdgeStyle::Bad,
        ),
        edge(
            "svc-fs",
            "sts-fs",
            selector("fraud-score"),
            "Service selector app=fraud-score matches StatefulSet fraud-score",
            EdgeStyle::Plain,
        ),
        edge(
            "svc-pg",
            "dep-pg",
            selector("payments-gateway"),
            "Service selector app=payments-gateway matches Deployment payments-gateway",
            EdgeStyle::Bad,
        ),
        edge(
            "dep-pg",
            "ext",
            env_source("LEDGER_DB_HOST"),
            "env LEDGER_DB_HOST on Deployment payments-gateway names ledger-db.example.com, port 5432",
            EdgeStyle::Dotted,
        ),
    ]
}

fn ok_placed() -> Vec<Placed> {
    vec![
        placed("ing", 0, 1),
        placed("svc-co", 1, 1),
        placed("dep-co", 2, 1),
        placed("svc-fs", 3, 0),
        placed("svc-pg", 3, 1),
        placed("sts-fs", 4, 0),
        placed("dep-pg", 4, 1),
        placed("ext", 5, 1),
    ]
}

fn ok_graph() -> (TopologyGraph, Vec<Placed>) {
    let graph = TopologyGraph {
        nodes: ok_nodes(),
        edges: ok_edges(),
        ..TopologyGraph::default()
    };
    (graph, ok_placed())
}

fn layout(layers: u16, rows: u16, placed: Vec<Placed>) -> TopologyLayout {
    TopologyLayout {
        layers,
        rows,
        placed,
        reversed_edges: Vec::new(),
    }
}

/// Fills in the summary the engine would: counts of the objects and links the view holds.
fn summarised(mut view: TopologyView) -> TopologyView {
    view.graph.summary = TopologySummary::of(&view.graph.nodes, view.graph.edges.len());
    view
}

/// The mock's "ok" state: 8 objects and 7 links in payments and checkout.
pub fn view_ok() -> TopologyView {
    let (graph, placed) = ok_graph();
    summarised(TopologyView {
        graph,
        layout: layout(6, 2, placed),
    })
}

/// The mock's "partial": the Ingress node is a dashed placeholder, six links.
pub fn view_partial() -> TopologyView {
    let (mut graph, placed) = ok_graph();
    graph.nodes.retain(|n| n.id.0 != "ing");
    graph.edges.retain(|e| e.from.0 != "ing");
    graph.missing = vec![MissingNode {
        kind: "Ingress".to_owned(),
        why: QueryErrorKind::Forbidden,
        node: NodeId("missing-ingress".to_owned()),
    }];
    let mut stand_in = node(
        "missing-ingress",
        NodeKind::Placeholder,
        None,
        "Ingresses",
        Readiness::NotChecked,
        Tone::Idle,
        None,
    );
    // The mock's dashed box: "Ingresses" over "not readable".
    stand_in.lines = Some(CardLines::unreadable("Ingresses"));
    graph.nodes.insert(0, stand_in);
    summarised(TopologyView {
        graph,
        layout: layout(
            6,
            2,
            placed
                .into_iter()
                .map(|mut p| {
                    if p.node.0 == "ing" {
                        p.node = NodeId("missing-ingress".to_owned());
                    }
                    p
                })
                .collect(),
        ),
    })
}

fn capped(hidden_not_ready: u32) -> TopologyView {
    let (mut graph, mut placed_nodes) = ok_graph();
    let filler = TOPOLOGY_NODE_CAP.saturating_sub(graph.nodes.len());
    for i in 0..filler {
        let id = format!("fill-{i}");
        let layer = u16::try_from(i % 6).unwrap_or(0);
        // Rows from 3: the mock's Ingress is at row 1 and its "+ 262 more objects" box at row 2.
        let row = u16::try_from(3 + i / 6).unwrap_or(u16::MAX);
        graph.nodes.push(node(
            &id,
            NodeKind::Deployment,
            Some("batch"),
            &format!("worker-{i}"),
            counts(2, 2),
            Tone::Ok,
            None,
        ));
        placed_nodes.push(placed(&id, layer, row));
    }
    graph.cap = Some(CapNotice {
        total: 412,
        shown: u32::try_from(TOPOLOGY_NODE_CAP).unwrap_or(u32::MAX),
        hidden: vec![
            HiddenCount {
                kind: NodeKind::Deployment,
                count: 61,
            },
            HiddenCount {
                kind: NodeKind::StatefulSet,
                count: 4,
            },
            HiddenCount {
                kind: NodeKind::DaemonSet,
                count: 9,
            },
            HiddenCount {
                kind: NodeKind::Service,
                count: 134,
            },
            HiddenCount {
                kind: NodeKind::Ingress,
                count: 54,
            },
        ],
        hidden_not_ready,
    });
    // The mock puts the "+ 262 more objects" box in layer 0 at row 2, under its one Ingress
    // (`translate(TOPO_L, 24+2*TOPO_ROW)`), not at the foot of the layer: the filler above starts
    // at row 3.
    let mut more = node(
        "more",
        NodeKind::Placeholder,
        None,
        "+ 262 more objects",
        Readiness::NotChecked,
        Tone::Idle,
        None,
    );
    more.lines = Some(CardLines::hidden(262));
    graph.nodes.push(more);
    placed_nodes.push(placed("more", 0, 2));
    let rows = placed_nodes
        .iter()
        .map(|p| p.row)
        .max()
        .map_or(0, |r| r + 1);
    summarised(TopologyView {
        graph,
        layout: layout(6, rows, placed_nodes),
    })
}

/// The mock's "Ingress rules to a resource backend": the ok graph, and two rules that send to a
/// resource backend, which is not drawn.
pub fn view_resource_backends() -> TopologyView {
    let mut view = view_ok();
    view.graph.resource_backends = 2;
    view
}

/// The mock's "capped": 150 of 412 shown, every not-ready object among them.
pub fn view_capped() -> TopologyView {
    capped(0)
}

/// The mock's "capped, many failing": 150 of 412 shown and 38 hidden objects are not ready.
pub fn view_capped_many_failing() -> TopologyView {
    capped(38)
}

/// The cycle fixture's nodes.
fn cycle_nodes() -> Vec<TopologyNode> {
    vec![
        node(
            "dep-ping",
            NodeKind::Deployment,
            Some("loop"),
            "ping",
            counts(1, 1),
            Tone::Ok,
            None,
        ),
        node(
            "svc-pong",
            NodeKind::Service,
            Some("loop"),
            "pong",
            counts(1, 1),
            Tone::Ok,
            None,
        ),
        node(
            "dep-pong",
            NodeKind::Deployment,
            Some("loop"),
            "pong",
            counts(1, 1),
            Tone::Ok,
            None,
        ),
        node(
            "svc-ping",
            NodeKind::Service,
            Some("loop"),
            "ping",
            counts(1, 1),
            Tone::Ok,
            None,
        ),
    ]
}

fn cycle_edges() -> Vec<TopologyEdge> {
    vec![
        edge(
            "dep-ping",
            "svc-pong",
            env_source("PONG_URL"),
            "env PONG_URL on Deployment ping names pong.loop.svc, port 80",
            EdgeStyle::Plain,
        ),
        edge(
            "svc-pong",
            "dep-pong",
            selector("pong"),
            "Service selector app=pong matches Deployment pong",
            EdgeStyle::Plain,
        ),
        edge(
            "dep-pong",
            "svc-ping",
            env_source("PING_URL"),
            "env PING_URL on Deployment pong names ping.loop.svc, port 80",
            EdgeStyle::Plain,
        ),
        edge(
            "svc-ping",
            "dep-ping",
            selector("ping"),
            "Service selector app=ping matches Deployment ping",
            EdgeStyle::Plain,
        ),
    ]
}

/// Two Deployments calling each other's Service: one edge is reversed in the layout.
pub fn view_cycle() -> TopologyView {
    summarised(TopologyView {
        graph: TopologyGraph {
            nodes: cycle_nodes(),
            edges: cycle_edges(),
            ..TopologyGraph::default()
        },
        layout: TopologyLayout {
            layers: 4,
            rows: 1,
            placed: vec![
                placed("dep-ping", 0, 0),
                placed("svc-pong", 1, 0),
                placed("dep-pong", 2, 0),
                placed("svc-ping", 3, 0),
            ],
            reversed_edges: vec![3],
        },
    })
}
