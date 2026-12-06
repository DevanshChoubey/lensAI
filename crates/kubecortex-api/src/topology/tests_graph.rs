//! Graph tests: edges and their reasons, tones, scope, placeholders and the cap. Every expected
//! value is derived by hand in the test's comment from the plan's rules
//! (`docs/plans/wave-6.md`, "Topology") or the mock (`design/mock/index.html`, `TOPO`, read
//! 2026-11-29); none is copied from engine output (rule A6).

use super::build_graph;
use kubecortex_core::{
    CapNotice, EdgeStyle, EndpointsInput, EnvHostRef, IngressBackend, IngressInput, IngressRule,
    MissingKind, NamespaceScope, NodeKind, PortRef, QueryErrorKind, Readiness, ServiceInput,
    TOPOLOGY_NODE_CAP, Tone, TopologyGraph, TopologyInputs, WorkloadInput, WorkloadKind,
};
use std::collections::BTreeMap;

pub(super) fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

pub(super) fn service(ns: &str, name: &str, selector: &[(&str, &str)]) -> ServiceInput {
    ServiceInput {
        namespace: ns.to_owned(),
        name: name.to_owned(),
        selector: labels(selector),
        ports: vec![80],
    }
}

pub(super) fn env(var: &str, host: &str, port: Option<u16>) -> EnvHostRef {
    EnvHostRef {
        var: var.to_owned(),
        host: host.to_owned(),
        port,
    }
}

pub(super) fn workload(
    kind: WorkloadKind,
    ns: &str,
    name: &str,
    pod_labels: &[(&str, &str)],
    (ready, desired): (u32, u32),
    env_hosts: Vec<EnvHostRef>,
) -> WorkloadInput {
    WorkloadInput {
        kind,
        namespace: ns.to_owned(),
        name: name.to_owned(),
        pod_labels: labels(pod_labels),
        env_hosts,
        desired,
        ready,
    }
}

pub(super) fn endpoints(ns: &str, service: &str, ready: u32, total: u32) -> EndpointsInput {
    EndpointsInput {
        namespace: ns.to_owned(),
        service: service.to_owned(),
        ready,
        total,
    }
}

fn rule(host: Option<&str>, path: &str, backend: IngressBackend) -> IngressRule {
    IngressRule {
        host: host.map(str::to_owned),
        path: path.to_owned(),
        backend,
    }
}

fn to_service(name: &str, port: Option<PortRef>) -> IngressBackend {
    IngressBackend::Service {
        name: name.to_owned(),
        port,
    }
}

/// The scenario most tests below read. Namespaces `shop` and `risk`.
pub(super) fn scenario() -> TopologyInputs {
    TopologyInputs {
        ingresses: vec![IngressInput {
            namespace: "shop".to_owned(),
            name: "web".to_owned(),
            rules: vec![
                rule(
                    Some("shop.example.com"),
                    "/",
                    to_service("web", Some(PortRef::Number(80))),
                ),
                rule(
                    None,
                    "/api",
                    to_service("web", Some(PortRef::Name("http".to_owned()))),
                ),
                rule(Some("shop.example.com"), "/res", IngressBackend::Resource),
                rule(Some("shop.example.com"), "/gone", to_service("ghost", None)),
            ],
            default_backend: Some(to_service("web", None)),
        }],
        services: vec![
            service("shop", "web", &[("app", "web")]),
            service("shop", "cache", &[("app", "cache")]),
            service("shop", "headless", &[]),
            service("risk", "scorer", &[("app", "scorer")]),
        ],
        workloads: vec![
            workload(
                WorkloadKind::Deployment,
                "shop",
                "web",
                &[("app", "web"), ("tier", "fe")],
                (2, 2),
                vec![
                    env("SCORER_URL", "scorer.risk.svc", None),
                    env("DB_HOST", "db.example.com", Some(5432)),
                    env("CACHE_HOST", "cache", None),
                    env("OTHER_HOST", "nothing", None),
                    env("REPORT_URL", "report.shop", None),
                ],
            ),
            workload(
                WorkloadKind::StatefulSet,
                "shop",
                "cache",
                &[("app", "cache")],
                (1, 3),
                vec![],
            ),
            workload(
                WorkloadKind::Deployment,
                "risk",
                "scorer",
                &[("app", "scorer")],
                (0, 1),
                vec![],
            ),
        ],
        endpoints: vec![
            endpoints("shop", "web", 2, 2),
            endpoints("shop", "cache", 1, 3),
            endpoints("risk", "scorer", 0, 1),
        ],
        missing: vec![],
        pending: vec![],
    }
}

fn node_row(g: &TopologyGraph) -> Vec<(String, Tone, Readiness)> {
    g.nodes
        .iter()
        .map(|n| (n.id.0.clone(), n.tone, n.readiness))
        .collect()
}

fn edge_row(g: &TopologyGraph) -> Vec<(String, String, String, EdgeStyle)> {
    g.edges
        .iter()
        .map(|e| (e.from.0.clone(), e.to.0.clone(), e.why.clone(), e.style))
        .collect()
}

fn counts(ready: u32, total: u32) -> Readiness {
    Readiness::Counts { ready, total }
}

fn s(text: &str) -> String {
    text.to_owned()
}

#[test]
fn nodes_and_tones_of_the_scenario() {
    // provenance: derived by hand from the plan. Sorted by (kind rank, namespace, name); ids
    // are `Kind/namespace/name`. Tones by the documented rule: all ready Ok, none ready of
    // under half ready Bad, half or more but not all Warn, nothing wanted Idle (changed in the
    // close-out of Wave 6 from "Bad only when none are ready": the mock's `TOPO` paints 1 of 3
    // red, so shop/cache at 1 of 3 is now Bad, as is its StatefulSet; 1 of 2 stays Warn in
    // `tests_view`). Services read their EndpointSlice
    // counts (risk/scorer 0 of 1 Bad, shop/cache 1 of 3 Bad, shop/web 2 of 2 Ok); a Service
    // with no slice has 0 of 0 endpoints (headless: Idle). Workloads read ready of desired
    // (risk/scorer 0/1 Bad, shop/web 2/2 Ok, shop/cache 1/3 Bad). External hosts are Idle, Not
    // checked, id `ExternalHost//host[:port]`; `report.shop` is two labels naming no Service
    // `report` in `shop`, so it is a public name; an Ingress is Ok, Not checked.
    let g = build_graph(&scenario(), &NamespaceScope::All);
    let expected = vec![
        (s("Ingress/shop/web"), Tone::Ok, Readiness::NotChecked),
        (s("Service/risk/scorer"), Tone::Bad, counts(0, 1)),
        (s("Service/shop/cache"), Tone::Bad, counts(1, 3)),
        (s("Service/shop/headless"), Tone::Idle, counts(0, 0)),
        (s("Service/shop/web"), Tone::Ok, counts(2, 2)),
        (s("Deployment/risk/scorer"), Tone::Bad, counts(0, 1)),
        (s("Deployment/shop/web"), Tone::Ok, counts(2, 2)),
        (s("StatefulSet/shop/cache"), Tone::Bad, counts(1, 3)),
        (
            s("ExternalHost//db.example.com:5432"),
            Tone::Idle,
            Readiness::NotChecked,
        ),
        (
            s("ExternalHost//report.shop"),
            Tone::Idle,
            Readiness::NotChecked,
        ),
    ];
    assert_eq!(node_row(&g), expected);
    assert!(g.cap.is_none() && g.missing.is_empty());
}

#[test]
fn edges_say_why_they_exist() {
    // provenance: derived by hand from the plan's edge rules and the mock's wording
    // (`TOPO.edges`). Ingress rules: one edge per rule with a Service backend that exists
    // (`/gone` names no Service: no edge); the `resource` rule is counted, not drawn; the
    // default backend is an edge too. Selector: Service to each workload of its namespace whose
    // pod labels hold every selector pair (the headless Service has no selector: none). Env:
    // `scorer.risk.svc` is Service scorer in risk (Bad: red edge); `db.example.com:5432` is
    // external (dotted); `cache` is Service cache in the workload's own namespace (1 of 3 ready
    // is under half, so Bad: red edge, as the mock's edges to payments-gateway at 1 of 3);
    // `nothing` is a bare name matching no Service: no edge; `report.shop` is not a Service:
    // external (dotted). Sorted by (from, to, why).
    let g = build_graph(&scenario(), &NamespaceScope::All);
    let e = |from: &str, to: &str, why: &str, style| (s(from), s(to), s(why), style);
    let expected = vec![
        e(
            "Deployment/shop/web",
            "ExternalHost//db.example.com:5432",
            "env DB_HOST on Deployment web names db.example.com, port 5432",
            EdgeStyle::Dotted,
        ),
        e(
            "Deployment/shop/web",
            "ExternalHost//report.shop",
            "env REPORT_URL on Deployment web names report.shop",
            EdgeStyle::Dotted,
        ),
        e(
            "Deployment/shop/web",
            "Service/risk/scorer",
            "env SCORER_URL on Deployment web names scorer.risk.svc",
            EdgeStyle::Bad,
        ),
        e(
            "Deployment/shop/web",
            "Service/shop/cache",
            "env CACHE_HOST on Deployment web names cache",
            EdgeStyle::Bad,
        ),
        e(
            "Ingress/shop/web",
            "Service/shop/web",
            "Ingress default backend sends to Service web",
            EdgeStyle::Plain,
        ),
        e(
            "Ingress/shop/web",
            "Service/shop/web",
            "Ingress rule: any host /api sends to Service web, port http",
            EdgeStyle::Plain,
        ),
        e(
            "Ingress/shop/web",
            "Service/shop/web",
            "Ingress rule: shop.example.com / sends to Service web, port 80",
            EdgeStyle::Plain,
        ),
        e(
            "Service/risk/scorer",
            "Deployment/risk/scorer",
            "Service selector app=scorer matches Deployment scorer",
            EdgeStyle::Bad,
        ),
        e(
            "Service/shop/cache",
            "StatefulSet/shop/cache",
            "Service selector app=cache matches StatefulSet cache",
            EdgeStyle::Bad,
        ),
        e(
            "Service/shop/web",
            "Deployment/shop/web",
            "Service selector app=web matches Deployment web",
            EdgeStyle::Plain,
        ),
    ];
    assert_eq!(edge_row(&g), expected);
    assert_eq!(g.resource_backends, 1);
}

#[test]
fn a_selector_needs_every_pair_in_the_same_namespace() {
    // provenance: derived from Kubernetes label selector semantics (API reference: a Service
    // selects pods whose labels contain every selector pair) and the plan ("in the same
    // namespace"). Selector {app=web, tier=be} does not match labels {app=web, tier=fe}, and
    // Service app=web in `a` does not select a workload in `b`.
    let inputs = TopologyInputs {
        services: vec![
            service("a", "be", &[("app", "web"), ("tier", "be")]),
            service("a", "web", &[("app", "web")]),
        ],
        workloads: vec![
            workload(
                WorkloadKind::Deployment,
                "a",
                "fe",
                &[("app", "web"), ("tier", "fe")],
                (1, 1),
                vec![],
            ),
            workload(
                WorkloadKind::Deployment,
                "b",
                "other",
                &[("app", "web")],
                (1, 1),
                vec![],
            ),
        ],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let pairs: Vec<(String, String)> = g
        .edges
        .iter()
        .map(|e| (e.from.0.clone(), e.to.0.clone()))
        .collect();
    assert_eq!(pairs, [(s("Service/a/web"), s("Deployment/a/fe"))]);
}

#[test]
fn a_namespace_scope_drops_other_objects_and_marks_a_linked_service_outside_it() {
    // provenance: derived from the plan: objects outside the scope are dropped; "A Service in a
    // namespace outside the scope becomes a dashed OutOfScope placeholder, never silence"; and
    // from the mock's namespace-scope branch (a linked object outside it is "Outside scope",
    // not readable, dashed). `scorer.risk.svc` names namespace `risk` for certain (`.svc`), so
    // in scope `shop` it is an `OutOfScope` node: Idle, Not checked, and a dotted edge: the
    // mock's `topoSvg` classes an edge by its target's `c==="ext"`, which the "Outside scope"
    // box has (changed in the Wave 6 close-out from a plain edge "because the Service is in the
    // cluster"; the mock is the contract). The `risk` Service and Deployment are gone.
    let g = build_graph(&scenario(), &NamespaceScope::One(s("shop")));
    let ids: Vec<&str> = g.nodes.iter().map(|n| n.id.0.as_str()).collect();
    assert_eq!(
        ids,
        [
            "Ingress/shop/web",
            "Service/shop/cache",
            "Service/shop/headless",
            "Service/shop/web",
            "Deployment/shop/web",
            "StatefulSet/shop/cache",
            "ExternalHost//db.example.com:5432",
            "ExternalHost//report.shop",
            "OutOfScope/risk/scorer",
        ]
    );
    let outside = g
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::OutOfScope)
        .expect("an out of scope node");
    assert_eq!(
        (
            outside.tone,
            outside.readiness,
            outside.namespace.as_deref()
        ),
        (Tone::Idle, Readiness::NotChecked, Some("risk"))
    );
    let edge = g
        .edges
        .iter()
        .find(|e| e.to == outside.id)
        .expect("an edge to it");
    assert_eq!(edge.style, EdgeStyle::Dotted);
    assert_eq!(
        edge.why,
        "env SCORER_URL on Deployment web names scorer.risk.svc"
    );
}

#[test]
fn a_two_label_name_is_a_service_only_when_that_service_is_known() {
    // provenance: derived from the plan: `NAME.NS` names Service NAME, and "a dotted host that
    // is not cluster-local is an ExternalHost". `example.com` could read as Service `example`
    // in namespace `com`; with no such Service it is a public name. `cache.shop` is Service
    // cache in shop (exists): an edge to it, no external node. Under scope `shop`, `x.other`
    // names a namespace outside the scope, which the engine cannot see into: external. Edges
    // sort by (from, to): the two external ids sort before the Service id (`E` before `S`).
    let inputs = TopologyInputs {
        services: vec![service("shop", "cache", &[])],
        workloads: vec![workload(
            WorkloadKind::Deployment,
            "shop",
            "app",
            &[],
            (1, 1),
            vec![
                env("A_URL", "example.com", None),
                env("B_URL", "cache.shop", None),
                env("C_URL", "x.other", None),
            ],
        )],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::One(s("shop")));
    let targets: Vec<&str> = g.edges.iter().map(|e| e.to.0.as_str()).collect();
    assert_eq!(
        targets,
        [
            "ExternalHost//example.com",
            "ExternalHost//x.other",
            "Service/shop/cache",
        ]
    );
}

#[test]
fn an_unreadable_endpoint_slice_kind_is_not_checked_not_zero() {
    // provenance: derived from plan: "Idle ('Not checked') ... when EndpointSlices were not
    // readable". The decision reads `missing`, not an empty `endpoints` list: with EndpointSlice
    // readable and no slice for the Service it is 0 of 0 (Idle, counted); with the kind missing
    // it is Not checked, and the kind gets a placeholder (rule A1).
    let mut inputs = TopologyInputs {
        services: vec![service("a", "web", &[])],
        ..TopologyInputs::default()
    };
    let readable = build_graph(&inputs, &NamespaceScope::All);
    assert_eq!(
        node_row(&readable),
        [(s("Service/a/web"), Tone::Idle, counts(0, 0))]
    );
    inputs.missing = vec![MissingKind {
        kind: s("EndpointSlice"),
        why: QueryErrorKind::Forbidden,
    }];
    let g = build_graph(&inputs, &NamespaceScope::All);
    assert_eq!(
        node_row(&g),
        [
            (s("Service/a/web"), Tone::Idle, Readiness::NotChecked),
            (
                s("Placeholder//EndpointSlice"),
                Tone::Idle,
                Readiness::NotChecked
            ),
        ]
    );
    assert_eq!(g.missing.len(), 1);
    assert_eq!(
        g.missing.first().map(|m| m.why),
        Some(QueryErrorKind::Forbidden)
    );
}

#[test]
fn every_missing_kind_has_a_dashed_placeholder_node_named_in_missing() {
    // provenance: derived from the plan ("any forbidden kind is `missing`, drawn as a dashed
    // placeholder where the kind would sit with the notice naming it") and the mock's partial
    // state ("Ingresses / not readable").
    let inputs = TopologyInputs {
        missing: vec![
            MissingKind {
                kind: s("Ingress"),
                why: QueryErrorKind::Forbidden,
            },
            MissingKind {
                kind: s("Deployment"),
                why: QueryErrorKind::ConnectionFailed,
            },
        ],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let names: Vec<(&str, NodeKind)> = g.nodes.iter().map(|n| (n.name.as_str(), n.kind)).collect();
    assert_eq!(
        names,
        [
            ("Deployments", NodeKind::Placeholder),
            ("Ingresses", NodeKind::Placeholder),
        ]
    );
    let missing: Vec<(&str, QueryErrorKind, &str)> = g
        .missing
        .iter()
        .map(|m| (m.kind.as_str(), m.why, m.node.0.as_str()))
        .collect();
    assert_eq!(
        missing,
        [
            (
                "Deployment",
                QueryErrorKind::ConnectionFailed,
                "Placeholder//Deployment"
            ),
            ("Ingress", QueryErrorKind::Forbidden, "Placeholder//Ingress"),
        ]
    );
}

// ---- the cap ----

fn deployments(count: usize, ready: impl Fn(usize) -> (u32, u32)) -> Vec<WorkloadInput> {
    (0..count)
        .map(|i| {
            workload(
                WorkloadKind::Deployment,
                "n",
                &format!("d{i}"),
                &[("i", &i.to_string())],
                ready(i),
                vec![],
            )
        })
        .collect()
}

fn ids(g: &TopologyGraph) -> Vec<&str> {
    g.nodes.iter().map(|n| n.id.0.as_str()).collect()
}

fn hidden(notice: &CapNotice) -> Vec<(NodeKind, u32)> {
    notice.hidden.iter().map(|h| (h.kind, h.count)).collect()
}

#[test]
fn the_cap_keeps_150_and_hides_the_rest_by_namespace_kind_and_name() {
    // provenance: derived by hand from the plan ("the rest by (namespace, kind rank, name)",
    // cap 150). 100 Services s0..s99 (endpoints readable, none listed: 0 of 0, Idle) and 60
    // Deployments d0..d59 (1 of 1 Ok), no edges: 160 nodes, none failing. Services have kind
    // rank 1, Deployments 2, so all 100 Services are kept and 50 of the 60 Deployments, in name
    // order as strings: d0, d1, d10..d19, d2, d20..d29, d3, ..., d5, d50..d59, d6, d7, d8, d9.
    // The last 10 of that order are hidden: d54 to d59 and d6 to d9.
    let inputs = TopologyInputs {
        services: (0..100)
            .map(|i| service("n", &format!("s{i}"), &[]))
            .collect(),
        workloads: deployments(60, |_| (1, 1)),
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    // Derived from the cap rule: a capped graph holds the 150 kept nodes plus the `+ N more objects`
    // placeholder, which is not an object and is outside the cap.
    assert_eq!(g.nodes.len(), TOPOLOGY_NODE_CAP + 1);
    let notice = g.cap.as_ref().expect("capped");
    assert_eq!((notice.total, notice.shown), (160, 150));
    let more_node = g
        .nodes
        .iter()
        .find(|n| n.id.0 == "Placeholder//more")
        .expect("more");
    assert_eq!(more_node.name, "+ 10 more objects");
    assert_eq!(hidden(notice), [(NodeKind::Deployment, 10)]);
    assert_eq!(notice.hidden_not_ready, 0);
    let present = ids(&g);
    for gone in [
        "d6", "d7", "d8", "d9", "d54", "d55", "d56", "d57", "d58", "d59",
    ] {
        assert!(
            !present.contains(&format!("Deployment/n/{gone}").as_str()),
            "{gone}"
        );
    }
    for kept in ["d0", "d1", "d10", "d53", "d5", "d50"] {
        assert!(
            present.contains(&format!("Deployment/n/{kept}").as_str()),
            "{kept}"
        );
    }
}

#[test]
fn not_ready_nodes_are_kept_first_and_the_notice_says_all_are_shown() {
    // provenance: derived by hand from the plan ("Kept first: Bad and Warn nodes"). Same 160
    // nodes, but d9 and d8 are 0/1 (Bad) and d7 is 1/2 (Warn). Those three are kept ahead of
    // the name order, so of the remaining 57 Deployments (d0..d59 without d7, d8, d9) only 47
    // fit after the 100 Services: the last 10 by string order are hidden, d51 to d59 and d6.
    // hidden_not_ready is 0: every not-ready object is shown.
    let inputs = TopologyInputs {
        services: (0..100)
            .map(|i| service("n", &format!("s{i}"), &[]))
            .collect(),
        workloads: deployments(60, |i| match i {
            8 | 9 => (0, 1),
            7 => (1, 2),
            _ => (1, 1),
        }),
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let notice = g.cap.as_ref().expect("capped");
    assert_eq!(hidden(notice), [(NodeKind::Deployment, 10)]);
    assert_eq!(notice.hidden_not_ready, 0);
    let present = ids(&g);
    for kept in ["d7", "d8", "d9"] {
        assert!(
            present.contains(&format!("Deployment/n/{kept}").as_str()),
            "{kept}"
        );
    }
    for gone in [
        "d6", "d51", "d52", "d53", "d54", "d55", "d56", "d57", "d58", "d59",
    ] {
        assert!(
            !present.contains(&format!("Deployment/n/{gone}").as_str()),
            "{gone}"
        );
    }
}

#[test]
fn more_failing_than_the_cap_says_how_many_hidden_are_not_ready() {
    // provenance: derived from the plan ("When Bad and Warn nodes alone exceed the cap the
    // notice says so and names how many of the hidden are not ready") and the mock's "capped,
    // many failing". 160 Deployments d000..d159, all 0/1 (Bad): 150 kept in name order, d150
    // to d159 hidden, and all 10 hidden are not ready.
    let inputs = TopologyInputs {
        workloads: (0..160)
            .map(|i| {
                workload(
                    WorkloadKind::Deployment,
                    "n",
                    &format!("d{i:03}"),
                    &[],
                    (0, 1),
                    vec![],
                )
            })
            .collect(),
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let notice = g.cap.as_ref().expect("capped");
    assert_eq!((notice.total, notice.shown), (160, 150));
    assert_eq!(hidden(notice), [(NodeKind::Deployment, 10)]);
    assert_eq!(notice.hidden_not_ready, 10);
    let present = ids(&g);
    assert!(present.contains(&"Deployment/n/d149"));
    assert!(!present.contains(&"Deployment/n/d150"));
}

#[test]
fn neighbours_of_a_failing_node_are_kept_before_the_rest() {
    // provenance: derived by hand from the plan ("Bad and Warn nodes, then their neighbours,
    // then the rest"). Deployment `bad` (0/1) and its Service `front` (selector app=bad), plus
    // 150 Ok Deployments w000..w149 with no edges: 152 nodes. Kept: `bad`, then `front` (a
    // neighbour), then w000..w147 in name order (148 of them): 150. Hidden: w148 and w149. The
    // edge between the two kept nodes stays.
    let mut workloads = vec![workload(
        WorkloadKind::Deployment,
        "n",
        "bad",
        &[("app", "bad")],
        (0, 1),
        vec![],
    )];
    workloads.extend((0..150).map(|i| {
        workload(
            WorkloadKind::Deployment,
            "n",
            &format!("w{i:03}"),
            &[],
            (1, 1),
            vec![],
        )
    }));
    let inputs = TopologyInputs {
        services: vec![service("n", "front", &[("app", "bad")])],
        workloads,
        endpoints: vec![endpoints("n", "front", 1, 1)],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let present = ids(&g);
    // Derived from the cap rule: a capped graph holds the 150 kept nodes plus the `+ N more objects`
    // placeholder, which is not an object and is outside the cap.
    assert_eq!(g.nodes.len(), 151);
    assert!(present.contains(&"Placeholder//more"));
    assert!(present.contains(&"Deployment/n/bad") && present.contains(&"Service/n/front"));
    assert!(present.contains(&"Deployment/n/w147"));
    assert!(!present.contains(&"Deployment/n/w148") && !present.contains(&"Deployment/n/w149"));
    assert_eq!(g.edges.len(), 1);
}

#[test]
fn placeholders_count_toward_the_cap_and_are_never_hidden() {
    // provenance: derived from the cap rule (at most 150 nodes) and rule A1 (a kind that could
    // not be read is always shown). 150 Ok Deployments d000..d149 and Ingresses forbidden: the
    // placeholder takes one of the 150, so 149 objects are shown and d149 is hidden. `total`
    // and `shown` count objects, not placeholders.
    let inputs = TopologyInputs {
        workloads: (0..150)
            .map(|i| {
                workload(
                    WorkloadKind::Deployment,
                    "n",
                    &format!("d{i:03}"),
                    &[],
                    (1, 1),
                    vec![],
                )
            })
            .collect(),
        missing: vec![MissingKind {
            kind: s("Ingress"),
            why: QueryErrorKind::Forbidden,
        }],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    // 149 kept objects, the Ingress placeholder, and the `+ 1 more objects` placeholder.
    assert_eq!(g.nodes.len(), 151);
    let notice = g.cap.as_ref().expect("capped");
    assert_eq!((notice.total, notice.shown), (150, 149));
    assert_eq!(hidden(notice), [(NodeKind::Deployment, 1)]);
    assert!(ids(&g).contains(&"Placeholder//Ingress"));
    assert!(!ids(&g).contains(&"Deployment/n/d149"));
}

#[test]
fn a_graph_at_the_cap_is_not_capped() {
    // provenance: derived from the cap rule: more than 150 is capped; exactly 150 is not.
    let inputs = TopologyInputs {
        workloads: deployments(150, |_| (1, 1)),
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    assert_eq!(g.nodes.len(), 150);
    assert!(g.cap.is_none());
}

#[test]
fn edges_of_hidden_nodes_are_dropped() {
    // provenance: derived from the cap rule: an edge is drawn only when both ends are. 151 Ok
    // Deployments d000..d150 (no Services except `s`, selecting only d150) make 152 nodes:
    // `s` (rank 1) sorts before the Deployments, so d149 and d150 are the two hidden ones, and
    // the edge `s` to d150 is dropped with d150.
    let workloads: Vec<WorkloadInput> = (0..151)
        .map(|i| {
            workload(
                WorkloadKind::Deployment,
                "n",
                &format!("d{i:03}"),
                &[("app", if i == 150 { "x" } else { "y" })],
                (1, 1),
                vec![],
            )
        })
        .collect();
    let inputs = TopologyInputs {
        services: vec![service("n", "s", &[("app", "x")])],
        workloads,
        endpoints: vec![endpoints("n", "s", 1, 1)],
        ..TopologyInputs::default()
    };
    let g = build_graph(&inputs, &NamespaceScope::All);
    let present = ids(&g);
    assert!(!present.contains(&"Deployment/n/d150"));
    assert!(!present.contains(&"Deployment/n/d149"));
    assert!(present.contains(&"Service/n/s"));
    assert_eq!(g.edges, []);
}
