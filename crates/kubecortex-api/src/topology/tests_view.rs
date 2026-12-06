//! `topology_view` states, the step 0 fixtures against the engine, and the no-credential check.
//! Expected values are derived by hand in each test's comment (rule A6).

use super::tests_graph::{env, scenario, service, workload};
use super::{host_of_env, topology_view};
use kubecortex_core::{
    CardLines, IngressInput, MissingKind, NamespaceScope, NodeKind, QueryErrorKind,
    TOPOLOGY_NODE_CAP, TopologyInputs, TopologyOutcome, TopologyView, WorkloadKind,
};

fn missing(kinds: &[(&str, QueryErrorKind)]) -> Vec<MissingKind> {
    kinds
        .iter()
        .map(|(kind, why)| MissingKind {
            kind: (*kind).to_owned(),
            why: *why,
        })
        .collect()
}

fn view(outcome: TopologyOutcome) -> TopologyView {
    match outcome {
        TopologyOutcome::View(view) => view,
        other @ (TopologyOutcome::Connecting { .. }
        | TopologyOutcome::NoWorkloads
        | TopologyOutcome::NoAccess { .. }
        | TopologyOutcome::Unsupported { .. }) => panic!("expected a view, got {other:?}"),
    }
}

#[test]
fn nothing_listed_and_no_workload_is_the_empty_state() {
    // derived from the plan: "no workloads in scope is the empty state only when every kind
    // listed successfully". An empty input with nothing missing is that.
    let outcome = topology_view(&TopologyInputs::default(), &NamespaceScope::All);
    assert_eq!(outcome, TopologyOutcome::NoWorkloads);
}

#[test]
fn services_and_ingresses_without_workloads_are_still_no_workloads() {
    // derived from the plan: the empty state is about workloads ("Topology draws Deployments,
    // StatefulSets and DaemonSets with the Services and Ingresses that reach them"; the mock's
    // empty state says there are none in scope). Services alone are not drawn.
    let mut inputs = scenario();
    inputs.workloads.clear();
    assert_eq!(
        topology_view(&inputs, &NamespaceScope::All),
        TopologyOutcome::NoWorkloads
    );
}

#[test]
fn workloads_elsewhere_do_not_make_this_scope_a_graph() {
    // derived from the plan: scope One("empty-ns") holds no workload, and every kind listed:
    // the empty state, though other namespaces have some.
    assert_eq!(
        topology_view(&scenario(), &NamespaceScope::One("empty-ns".to_owned())),
        TopologyOutcome::NoWorkloads
    );
}

#[test]
fn every_workload_kind_unreadable_is_no_access_never_no_workloads() {
    // derived from the plan: "If every workload kind is forbidden, the screen must not say 'no
    // workloads'; it shows the page-level 'no access' panel". The kinds come back with why,
    // including a kind that failed for another reason, and Ingresses and the rest alongside.
    let inputs = TopologyInputs {
        missing: missing(&[
            ("DaemonSet", QueryErrorKind::ConnectionFailed),
            ("Deployment", QueryErrorKind::Forbidden),
            ("Ingress", QueryErrorKind::Forbidden),
            ("StatefulSet", QueryErrorKind::Forbidden),
        ]),
        ..TopologyInputs::default()
    };
    let outcome = topology_view(&inputs, &NamespaceScope::All);
    let TopologyOutcome::NoAccess { kinds } = outcome else {
        panic!("expected no access, got {outcome:?}");
    };
    assert_eq!(kinds, inputs.missing);
}

#[test]
fn one_unreadable_workload_kind_is_a_graph_with_a_placeholder() {
    // derived from the plan: only when ALL workload kinds are missing is it "no access"; with
    // Deployments forbidden and the other two readable the graph is drawn (here, empty of
    // workloads) with a dashed "Deployments" box and the kind named in `missing`: never the
    // empty state, since a kind could not be listed.
    let inputs = TopologyInputs {
        missing: missing(&[("Deployment", QueryErrorKind::Forbidden)]),
        ..TopologyInputs::default()
    };
    let v = view(topology_view(&inputs, &NamespaceScope::All));
    assert_eq!(v.graph.nodes.len(), 1);
    assert_eq!(
        v.graph.nodes.first().map(|n| n.kind),
        Some(NodeKind::Placeholder)
    );
    assert_eq!(v.graph.missing.len(), 1);
    assert_eq!((v.layout.layers, v.layout.rows), (1, 1));
}

#[test]
fn no_workloads_and_a_forbidden_ingress_is_not_the_empty_state() {
    // derived from rule A1: nothing was found, but Ingresses could not be listed, so "none
    // found" is not known to be true. A view with the placeholder, not `NoWorkloads`.
    let inputs = TopologyInputs {
        missing: missing(&[("Ingress", QueryErrorKind::Forbidden)]),
        ..TopologyInputs::default()
    };
    assert!(matches!(
        topology_view(&inputs, &NamespaceScope::All),
        TopologyOutcome::View(_)
    ));
}

#[test]
fn a_cap_does_not_make_the_empty_state() {
    // derived from rule A1 and the cap rule: 160 Services and one Deployment: 161 nodes, the
    // Deployment may sort out of the 150 kept (Services rank first), but the scope has a
    // workload, so it is a capped view and the notice counts the Deployment as hidden.
    let inputs = TopologyInputs {
        services: (0..160)
            .map(|i| service("n", &format!("s{i:03}"), &[]))
            .collect(),
        workloads: vec![workload(
            WorkloadKind::Deployment,
            "n",
            "only",
            &[],
            (1, 1),
            vec![],
        )],
        ..TopologyInputs::default()
    };
    let v = view(topology_view(&inputs, &NamespaceScope::All));
    // 150 kept nodes plus the `+ 11 more objects` placeholder (not an object, outside the cap).
    assert_eq!(v.graph.nodes.len(), TOPOLOGY_NODE_CAP + 1);
    let notice = v.graph.cap.as_ref().expect("capped");
    assert_eq!((notice.total, notice.shown), (161, 150));
    assert_eq!(notice.hidden_total(), 11);
}

#[test]
fn the_view_holds_the_graph_and_its_layout() {
    // derived: the view's layout places exactly the graph's nodes.
    let v = view(topology_view(&scenario(), &NamespaceScope::All));
    assert_eq!(v.layout.placed.len(), v.graph.nodes.len());
    for (node, placed) in v.graph.nodes.iter().zip(&v.layout.placed) {
        assert_eq!(node.id, placed.node);
    }
}

// ---- the summary, the `+ N more objects` box and the banner order ----

#[test]
fn the_summary_counts_objects_and_links_and_orders_namespaces_like_the_mock() {
    // derived from the mock's header "8 objects and 7 links in payments and checkout" and the
    // mock's TOPO data: payments holds 4 objects (2 Services, a StatefulSet, a Deployment),
    // checkout 3 (Ingress, Service, Deployment), plus 1 external host with no namespace. 8
    // objects, 7 links; the namespace with more objects comes first.
    #[cfg(feature = "fixtures")]
    {
        let v = view(topology_view(
            &crate::topology_fixtures::inputs_ok(),
            &NamespaceScope::All,
        ));
        let s = &v.graph.summary;
        assert_eq!((s.objects, s.edges), (8, 7));
        assert_eq!(s.namespaces, ["payments", "checkout"]);
        // The hand-built view agrees.
        assert_eq!(crate::topology_fixtures::view_ok().graph.summary, *s);
    }
}

#[test]
fn stand_in_boxes_are_not_objects() {
    // derived from the summary rule: an Ingresses placeholder and the `+ N more objects` box are
    // stand-ins. One Deployment in one namespace, Ingresses unreadable: 1 object, 0 links.
    let inputs = TopologyInputs {
        workloads: vec![workload(
            WorkloadKind::Deployment,
            "n",
            "only",
            &[],
            (1, 1),
            vec![],
        )],
        missing: missing(&[("Ingress", QueryErrorKind::Forbidden)]),
        ..TopologyInputs::default()
    };
    let v = view(topology_view(&inputs, &NamespaceScope::All));
    assert_eq!(v.graph.nodes.len(), 2);
    assert_eq!(v.graph.summary.objects, 1);
    assert_eq!(v.graph.summary.edges, 0);
    assert_eq!(v.graph.summary.namespaces, ["n"]);
}

#[test]
fn the_more_box_has_a_cell_under_the_first_node_of_layer_zero_and_the_banner_order_is_the_mocks() {
    // derived from the mock's capped state: "+ 262 more objects" sits in layer 0 right under the
    // layer's first node (the mock's one Ingress, `translate(TOPO_L, 24+2*TOPO_ROW)` against the
    // Ingress at `r:1`), and the banner says Deployments, StatefulSets, DaemonSets, Services,
    // Ingresses. Here: 3 Ingresses (each to a Service) kept first because every Service is
    // 0 of 1 ready (Bad), plus filler Services and Deployments to pass 150. The hidden counts
    // are worked out below from the numbers.
    let mut services: Vec<_> = (0..3)
        .map(|i| service("n", &format!("a{i}"), &[]))
        .collect();
    services.extend((0..100).map(|i| service("n", &format!("s{i:03}"), &[])));
    let workloads: Vec<_> = (0..60)
        .map(|i| {
            workload(
                WorkloadKind::Deployment,
                "n",
                &format!("d{i:02}"),
                &[],
                (1, 1),
                vec![],
            )
        })
        .collect();
    let inputs = TopologyInputs {
        services,
        workloads,
        ..TopologyInputs::default()
    };
    // 163 objects, no Ingress, no failing node: nothing is kept first, so the cap keeps the first
    // 150 by namespace, kind rank, name: all 103 Services and 47 Deployments. 13 Deployments
    // are hidden.
    let v = view(topology_view(&inputs, &NamespaceScope::All));
    let notice = v.graph.cap.as_ref().expect("capped");
    assert_eq!((notice.total, notice.shown), (163, 150));
    let kinds: Vec<_> = notice.hidden.iter().map(|h| (h.kind, h.count)).collect();
    assert_eq!(kinds, [(NodeKind::Deployment, 13)]);
    let more = v
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Placeholder)
        .expect("the more box");
    assert_eq!(more.name, "+ 13 more objects");
    // The mock's box: "Hidden" over "+ 262 more objects" (here 13).
    assert_eq!(
        more.lines,
        Some(CardLines {
            first: "Hidden".to_owned(),
            second: "+ 13 more objects".to_owned()
        })
    );
    let cell = v.placed(&more.id).expect("a cell");
    // No Service selects a Deployment and no workload names a host, so none of the 150 kept
    // nodes has a link and all sit in layer 0, so the layer is 151 long. Changed from "row 150,
    // below them all" (Wave 6 close-out): at the foot of a long first column the box was off
    // screen, and the mock puts it directly under the layer's first node, so it is row 1.
    assert_eq!((cell.layer, cell.row), (0, 1));
    assert_eq!(v.graph.summary.objects, 150);
}

#[test]
fn hidden_kinds_come_in_the_banner_order() {
    // derived from the mock banner "61 Deployments, 4 StatefulSets, 9 DaemonSets, 134 Services
    // and 54 Ingresses": the order is Deployment, StatefulSet, DaemonSet, Service, Ingress.
    // Here 150 Ingresses in namespace a fill the cap (namespace sorts first), and one Service,
    // StatefulSet, DaemonSet and Deployment in namespace z are all hidden.
    let ingresses: Vec<_> = (0..150)
        .map(|i| IngressInput {
            namespace: "a".to_owned(),
            name: format!("i{i:03}"),
            rules: vec![],
            default_backend: None,
        })
        .collect();
    let mut inputs = TopologyInputs {
        ingresses,
        ..TopologyInputs::default()
    };
    inputs.services.push(service("z", "svc", &[]));
    inputs.workloads = vec![
        workload(WorkloadKind::DaemonSet, "z", "ds", &[], (1, 1), vec![]),
        workload(WorkloadKind::StatefulSet, "z", "sts", &[], (1, 1), vec![]),
        workload(WorkloadKind::Deployment, "z", "dep", &[], (1, 1), vec![]),
    ];
    let v = view(topology_view(&inputs, &NamespaceScope::All));
    let kinds: Vec<_> = v
        .graph
        .cap
        .as_ref()
        .expect("capped")
        .hidden
        .iter()
        .map(|h| h.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            NodeKind::Deployment,
            NodeKind::StatefulSet,
            NodeKind::DaemonSet,
            NodeKind::Service
        ]
    );
}

// ---- no credential anywhere ----

#[test]
fn no_credential_appears_in_any_debug_of_inputs_graph_layout_or_outcome() {
    // derived from rule D7 and the plan ("env values are reduced to host and port at parse
    // time and the original string is dropped"): the values below carry a secret in the
    // userinfo, the path and the query. Each secret is a distinct marker; none may appear in
    // the Debug of the inputs, the outcome, the graph or the layout, nor in an edge's reason.
    let secrets = [
        "hunter2-userinfo",
        "pa55-path-segment",
        "tok3n-query-value",
        "frag-secret-marker",
    ];
    let values = [
        (
            "DATABASE_URL",
            "postgres://admin:hunter2-userinfo@db.example.com:5432/pa55-path-segment?password=tok3n-query-value#frag-secret-marker",
        ),
        (
            "CACHE_URL",
            "redis://:hunter2-userinfo@cache.shop.svc/0?auth=tok3n-query-value",
        ),
        (
            "API_URL",
            "https://svc.example.com/pa55-path-segment/v1?key=tok3n-query-value",
        ),
    ];
    let env_hosts: Vec<_> = values
        .iter()
        .map(|(var, value)| host_of_env(var, value).expect("a host"))
        .collect();
    let mut inputs = TopologyInputs {
        workloads: vec![workload(
            WorkloadKind::Deployment,
            "shop",
            "app",
            &[],
            (1, 1),
            env_hosts,
        )],
        ..TopologyInputs::default()
    };
    inputs.workloads.push(workload(
        WorkloadKind::Deployment,
        "shop",
        "other",
        &[],
        (1, 1),
        vec![env("X_URL", "x.example.com", None)],
    ));
    let outcome = topology_view(&inputs, &NamespaceScope::All);
    let v = view(outcome.clone());
    // derived from the edge rules: db.example.com, svc.example.com and x.example.com are
    // external hosts (three edges); cache.shop.svc names a Service that is not listed, so it
    // draws no edge (a wrong edge would be a guess).
    assert_eq!(v.graph.edges.len(), 3, "three external-host edges");
    let mut shown = format!("{inputs:?} {outcome:?} {:?} {:?}", v.graph, v.layout);
    for e in &v.graph.edges {
        shown.push_str(&e.why);
    }
    for secret in secrets {
        assert!(!shown.contains(secret), "{secret} leaked");
    }
    for word in ["admin", "password", "auth=", "key="] {
        assert!(!shown.contains(word), "{word} leaked");
    }
    assert!(shown.contains("db.example.com") && shown.contains("svc.example.com"));
}

// ---- the step 0 fixtures against the engine ----

#[cfg(feature = "fixtures")]
mod fixtures {
    use super::*;
    use crate::topology_fixtures as fx;
    use kubecortex_core::{EdgeStyle, Tone};
    use std::collections::BTreeMap;

    /// (kind, namespace, name) of each node: ids differ between the hand-built views (`ing`,
    /// `svc-co`) and the engine (`Kind/namespace/name`).
    type Key = (NodeKind, Option<String>, String);

    fn by_key(v: &TopologyView) -> BTreeMap<Key, (String, Tone, u16, u16)> {
        v.graph
            .nodes
            .iter()
            .map(|n| {
                let cell = v.placed(&n.id).expect("placed");
                (
                    (n.kind, n.namespace.clone(), n.name.clone()),
                    (n.readiness.label(), n.tone, cell.layer, cell.row),
                )
            })
            .collect()
    }

    fn key_of(v: &TopologyView, id: &kubecortex_core::NodeId) -> Key {
        let n = v.graph.nodes.iter().find(|n| &n.id == id).expect("a node");
        (n.kind, n.namespace.clone(), n.name.clone())
    }

    fn edges_by_key(v: &TopologyView) -> Vec<(Key, Key, String, EdgeStyle)> {
        let mut edges: Vec<_> = v
            .graph
            .edges
            .iter()
            .map(|e| (key_of(v, &e.from), key_of(v, &e.to), e.why.clone(), e.style))
            .collect();
        edges.sort_by(|a, b| a.2.cmp(&b.2));
        edges
    }

    #[test]
    fn the_ok_view_matches_the_hand_built_one_except_where_documented() {
        // derived: the hand-built `view_ok` comes from the mock's TOPO text. The engine builds
        // the same 8 nodes and 7 edges with the same words and the same layers. It differs in
        // exactly one documented way, asserted below:
        //  1. Rows: the mock puts single-node layers on row 1 (hand placement); the engine
        //     numbers rows from 0 in each layer, so those nodes are row 0. Layers with two
        //     nodes (3 and 4) have the same rows as the mock.
        // (Wave 6 close-out: the tones used to be a second difference, because the rule was
        // "Bad only when none are ready" and gave Warn for the mock's 1 of 3. The rule is now Bad
        // under half ready, Warn from half to all, which gives the mock's red payments-gateway
        // (1 of 3) and amber fraud-score (1 of 2), and the edges to a Bad node are red, as the
        // mock's `topoSvg` colours an edge by its target's `c==="bad"`. So tones and edge styles
        // now equal the hand-built view's.)
        let engine = view(topology_view(&fx::inputs_ok(), &NamespaceScope::All));
        let hand = fx::view_ok();
        let (e, h) = (by_key(&engine), by_key(&hand));
        assert_eq!(e.len(), 8);
        assert_eq!(e.keys().collect::<Vec<_>>(), h.keys().collect::<Vec<_>>());
        for (key, (words, tone, layer, row)) in &e {
            let (hw, ht, hl, hr) = h.get(key).expect("same node");
            assert_eq!(words, hw, "readiness words of {key:?}");
            assert_eq!(layer, hl, "layer of {key:?}");
            let single = matches!(layer, 0..=2 | 5);
            if single {
                assert_eq!((*row, *hr), (0, 1), "row of {key:?}");
            } else {
                assert_eq!(row, hr, "row of {key:?}");
            }
            assert_eq!(tone, ht, "tone of {key:?}");
        }
        let (ee, he) = (edges_by_key(&engine), edges_by_key(&hand));
        assert_eq!(ee.len(), 7);
        for ((ef, et, ew, es), (hf, ht, hw, hs)) in ee.iter().zip(&he) {
            assert_eq!((ef, et, ew), (hf, ht, hw));
            assert_eq!(es, hs, "{ew}");
        }
        assert_eq!(
            (engine.layout.layers, engine.layout.rows),
            (hand.layout.layers, hand.layout.rows)
        );
    }

    #[test]
    fn the_engine_caps_the_412_object_fixture_and_puts_the_box_on_the_first_screen() {
        // derived: `inputs_capped` is the mock's 8 objects plus 60 Ingresses, 130 Services, 214
        // workloads (200 + 10 + 4) = 412 objects, so the cap shows 150 and hides 262, as the
        // mock's capped banner says. The not-ready objects (checkout-api's callees: 4 of them)
        // are kept first. Layer 0 holds every source (the Ingresses and the Services nothing
        // selects), well over a screen's rows, so the box must not be at its foot: it takes row 1.
        let v = view(topology_view(&fx::inputs_capped(), &NamespaceScope::All));
        let cap = v.graph.cap.as_ref().expect("capped");
        assert_eq!((cap.total, cap.shown, cap.hidden_not_ready), (412, 150, 0));
        let more = v
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Placeholder)
            .expect("the more box");
        assert_eq!(more.name, "+ 262 more objects");
        let cell = v.placed(&more.id).expect("a cell");
        assert_eq!((cell.layer, cell.row), (0, 1));
        let layer_zero = v.layout.placed.iter().filter(|p| p.layer == 0).count();
        assert!(
            layer_zero > 20,
            "layer 0 has {layer_zero} nodes: a long first column"
        );
    }

    #[test]
    fn a_watch_still_connecting_is_never_no_workloads_or_no_access() {
        // derived from rule A1 and the mock's connecting state: with Ingresses and EndpointSlices
        // not yet answered, nothing is drawn as current. Even inputs that otherwise read as "no
        // workloads" (nothing listed) or "no access" (every workload kind missing) answer
        // `Connecting`, naming the kinds, so neither a refusal nor an empty cluster is claimed.
        let waiting = vec!["Ingress".to_owned(), "EndpointSlice".to_owned()];
        let empty = TopologyInputs {
            pending: waiting.clone(),
            ..TopologyInputs::default()
        };
        let all_missing = TopologyInputs {
            pending: waiting.clone(),
            missing: missing(&[
                ("Deployment", QueryErrorKind::Forbidden),
                ("StatefulSet", QueryErrorKind::Forbidden),
                ("DaemonSet", QueryErrorKind::Forbidden),
            ]),
            ..TopologyInputs::default()
        };
        for inputs in [&empty, &all_missing] {
            assert_eq!(
                topology_view(inputs, &NamespaceScope::All),
                TopologyOutcome::Connecting {
                    waiting: waiting.clone()
                }
            );
        }
    }

    #[test]
    fn the_unreadable_ingresses_box_says_ingresses_over_not_readable() {
        // derived from the mock's partial state: the dashed box's two lines are `k:"Ingresses"`
        // and `n:"not readable"` (`nodes.map(... k:"Ingresses", ns:"", n:"not readable" ...)`).
        let engine = view(topology_view(
            &fx::inputs_ingresses_forbidden(),
            &NamespaceScope::All,
        ));
        let boxes: Vec<_> = engine
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Placeholder)
            .map(|n| n.lines.clone())
            .collect();
        assert_eq!(
            boxes,
            [Some(CardLines {
                first: "Ingresses".to_owned(),
                second: "not readable".to_owned()
            })]
        );
        // The hand-built view the example draws says the same words.
        let hand = fx::view_partial();
        assert!(
            hand.graph
                .nodes
                .iter()
                .any(|n| n.kind == NodeKind::Placeholder
                    && n.lines.as_ref().map(|l| (&l.first[..], &l.second[..]))
                        == Some(("Ingresses", "not readable")))
        );
    }

    #[test]
    fn the_partial_view_matches_the_hand_built_one() {
        // derived: the mock's partial state: Ingresses forbidden gives a dashed placeholder
        // "Ingresses: not readable" at layer 0 and 6 links, with the other nodes in the same
        // layers as the ok view (the placeholder holds layer 0). Rows as in the ok view.
        let engine = view(topology_view(
            &fx::inputs_ingresses_forbidden(),
            &NamespaceScope::All,
        ));
        let hand = fx::view_partial();
        assert_eq!(engine.graph.nodes.len(), 8);
        assert_eq!(engine.graph.edges.len(), 6);
        assert_eq!(engine.graph.missing.len(), 1);
        assert_eq!(
            engine.graph.missing.first().map(|m| (&m.kind[..], m.why)),
            hand.graph.missing.first().map(|m| (&m.kind[..], m.why))
        );
        let (e, h) = (by_key(&engine), by_key(&hand));
        for (key, (words, _, layer, _)) in &e {
            let (hw, _, hl, _) = h.get(key).expect("same node");
            assert_eq!((words, layer), (hw, hl), "{key:?}");
        }
        assert_eq!((engine.layout.layers, engine.layout.rows), (6, 2));
    }

    #[test]
    fn the_cycle_view_differs_in_where_the_search_starts() {
        // derived: both are the same 4 nodes and 4 edges. The hand-built view starts at
        // Deployment ping (layer 0) and reverses the Service ping to Deployment ping edge. The
        // plan sorts nodes by kind rank first, so the search starts at Service ping (rank 1,
        // before the Deployments at rank 2): Service ping 0, Deployment ping 1, Service pong 2,
        // Deployment pong 3, and the edge back to Service ping (Deployment pong to Service
        // ping) is the one reversed. One edge reversed either way.
        let engine = view(topology_view(&fx::inputs_cycle(), &NamespaceScope::All));
        let hand = fx::view_cycle();
        assert_eq!(engine.graph.nodes.len(), hand.graph.nodes.len());
        assert_eq!(engine.graph.edges.len(), hand.graph.edges.len());
        assert_eq!(engine.layout.reversed_edges.len(), 1);
        assert_eq!(hand.layout.reversed_edges.len(), 1);
        let e = by_key(&engine);
        let layers: Vec<(String, u16)> = e
            .iter()
            .map(|((kind, _, name), (_, _, layer, _))| (format!("{kind:?} {name}"), *layer))
            .collect();
        let mut expected = vec![
            ("Service ping".to_owned(), 0),
            ("Deployment ping".to_owned(), 1),
            ("Service pong".to_owned(), 2),
            ("Deployment pong".to_owned(), 3),
        ];
        expected.sort();
        let mut got = layers;
        got.sort();
        assert_eq!(got, expected);
        let reversed = engine
            .layout
            .reversed_edges
            .first()
            .and_then(|i| engine.graph.edges.get(usize::try_from(*i).ok()?))
            .expect("a reversed edge");
        assert_eq!(
            (reversed.from.0.as_str(), reversed.to.0.as_str()),
            ("Deployment/loop/pong", "Service/loop/ping")
        );
    }

    #[test]
    fn the_412_fixture_is_capped_to_150_with_every_not_ready_object_shown() {
        // derived from the fixture's construction (60 Ingresses, 150 Services, 150 Deployments,
        // 20 StatefulSets, 32 DaemonSets: 412) and the cap rule. Every tenth Deployment i = 0,
        // 10, ..., 140 has 1 of 2 ready (Warn) and so does its Service's endpoint count: 15 + 15
        // = 30 not-ready nodes, far below 150, so all are kept and the notice says no hidden
        // object is not ready. The hidden counts add up to 412 - 150 = 262, as the mock's
        // "150 of 412 (262 hidden)". (The mock's per-kind breakdown, 61 Deployments, 54
        // Ingresses and so on, describes the mock's own 412; it is not this fixture's.)
        let v = view(topology_view(&fx::inputs_412(), &NamespaceScope::All));
        let notice = v.graph.cap.as_ref().expect("capped");
        assert_eq!((notice.total, notice.shown), (412, 150));
        assert_eq!(notice.hidden_total(), 262);
        assert_eq!(notice.hidden_not_ready, 0);
        // 150 kept nodes plus the `+ 262 more objects` placeholder.
        assert_eq!(v.graph.nodes.len(), TOPOLOGY_NODE_CAP + 1);
        let inputs = fx::inputs_412();
        let not_ready: Vec<&str> = inputs
            .workloads
            .iter()
            .filter(|w| w.ready < w.desired)
            .map(|w| w.name.as_str())
            .collect();
        assert_eq!(not_ready.len(), 15);
        for name in not_ready {
            for kind in [NodeKind::Deployment, NodeKind::Service] {
                assert!(
                    v.graph
                        .nodes
                        .iter()
                        .any(|n| n.kind == kind && n.name == name && n.tone == Tone::Warn),
                    "{kind:?} {name} must be shown"
                );
            }
        }
        let ids: std::collections::BTreeSet<_> = v.graph.nodes.iter().map(|n| &n.id).collect();
        for e in &v.graph.edges {
            assert!(ids.contains(&e.from) && ids.contains(&e.to));
        }
        assert_eq!(v.layout.placed.len(), 151);
    }

    #[test]
    fn the_workloads_forbidden_and_empty_fixtures_have_their_own_states() {
        // derived from the mock's states: "workloads forbidden" is the page-level no access
        // panel and "empty" the no-workloads state; they are different outcomes.
        assert!(matches!(
            topology_view(&fx::inputs_workloads_forbidden(), &NamespaceScope::All),
            TopologyOutcome::NoAccess { .. }
        ));
        assert_eq!(
            topology_view(&fx::inputs_empty(), &NamespaceScope::All),
            TopologyOutcome::NoWorkloads
        );
    }
}
