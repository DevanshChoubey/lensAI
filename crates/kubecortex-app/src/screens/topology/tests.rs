//! The Topology screen over the hand-built views of `kubecortex_api::topology_fixtures`.
//!
//! provenance: the expected words and numbers are the mock's (`TOPO` and `SCREENS.topology` in
//! `design/mock/index.html`, read 2026-11-29), worked by hand in each test. Where the mock's
//! text and a fixture disagree the test says which is followed and why.

use super::geometry::{self, Scale};
use super::{State, preview, words};
use crate::screens::pill::PillTone;
use crate::test_support::ready;
use crate::theme::Theme;
use egui::{Pos2, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::topology_fixtures as fx;
use kubecortex_core::{
    MissingKind, NamespaceScope, NodeId, NodeKind, QueryErrorKind, TopologyOutcome, TopologyView,
};

struct Shot {
    outcome: TopologyOutcome,
    state: State,
    scope: NamespaceScope,
}

fn harness(outcome: TopologyOutcome, selected: Option<&str>) -> Harness<'static, Shot> {
    let mut state = State::default();
    if let Some(id) = selected {
        state.select(NodeId(id.to_owned()));
    }
    let shot = Shot {
        outcome,
        state,
        scope: NamespaceScope::All,
    };
    let mut h = Harness::builder()
        .with_size(vec2(1135.0, 760.0))
        .build_ui_state(
            |ui, shot: &mut Shot| {
                if !ready(ui.ctx()) {
                    return;
                }
                preview(
                    ui,
                    &Theme::light(),
                    "staging-eu",
                    &shot.scope,
                    &mut shot.state,
                    &shot.outcome,
                );
            },
            shot,
        );
    h.run_steps(4);
    h
}

fn shown(h: &Harness<'_, Shot>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn ok() -> TopologyOutcome {
    TopologyOutcome::View(fx::view_ok())
}

#[test]
fn every_node_of_the_ok_view_is_a_card_with_its_readiness() {
    // provenance: mock TOPO nodes: Service payments-gateway "1 of 3 ready" (ep), Deployment
    // checkout-api (the demo's two pods, not the mock's 3), an external host with port 5432 and no readiness.
    let h = harness(ok(), None);
    for label in [
        "Ingress shop.example.com in checkout, Not checked",
        "Service checkout-api in checkout, 2 of 2 ready",
        "Deployment checkout-api in checkout, 2 of 2 ready",
        "Service fraud-score in payments, 1 of 2 ready",
        "Service payments-gateway in payments, 1 of 3 ready",
        "StatefulSet fraud-score in payments, 1 of 2 ready",
        "Deployment payments-gateway in payments, 1 of 3 ready",
        "External host ledger-db.example.com, port 5432, Not checked",
    ] {
        assert!(shown(&h, label), "no card for {label}");
    }
}

#[test]
fn a_click_selects_a_node_and_the_panel_says_why_its_edges_exist() {
    // provenance: mock topoSide for svc-pg: "Calls out to" Deployment payments-gateway, "Called
    // by" Deployment checkout-api, and the two edge sentences (TOPO edges 4 and 6).
    let mut h = harness(ok(), None);
    assert!(shown(&h, "Select a node to see"));
    h.get_by_label_contains("Service payments-gateway in payments")
        .click();
    h.run_steps(3);
    assert_eq!(
        h.state().state.selected(),
        Some(&NodeId("svc-pg".to_owned()))
    );
    assert!(shown(&h, "Why these edges exist"));
    assert!(shown(
        &h,
        "env PAYMENTS_URL on Deployment checkout-api names payments-gateway.payments.svc"
    ));
    assert!(shown(
        &h,
        "Service selector app=payments-gateway matches Deployment payments-gateway"
    ));
    assert!(shown(&h, "Deployment payments-gateway"));
    assert!(shown(&h, "Not fully ready: 1 of 3 ready."));
    // U26: the sentence is short and points at Events and Logs.
    assert!(shown(&h, "The reasons are in"));
    assert!(shown(&h, "and Logs."));
    assert!(!shown(&h, "Red edges lead to something"));
}

#[test]
fn a_selection_that_left_the_view_shows_the_hint() {
    // The selected id is not in the graph (it was a node of another scope): no stale panel.
    let h = harness(ok(), Some("gone"));
    assert!(shown(&h, "Select a node to see"));
    assert!(!shown(&h, "Why these edges exist"));
}

#[test]
fn an_external_host_is_not_checked_and_outside_the_cluster() {
    // provenance: mock topoSide for the ext node: "Reachability", "Not checked" and "outside the
    // cluster"; nothing to call out to ("nothing found").
    let h = harness(ok(), Some("ext"));
    assert!(shown(&h, "Reachability"));
    assert!(shown(&h, "outside the cluster"));
    assert!(shown(&h, "nothing found"));
}

#[test]
fn the_summary_counts_what_is_drawn() {
    // provenance: mock `what` for ok: "8 objects and 7 links in payments and checkout". The
    // fixture has 8 nodes and 7 edges; the engine's summary lists the namespaces with the most
    // objects first (payments 4, checkout 3), which is the mock's order.
    assert_eq!(
        words::summary(&fx::view_ok()),
        "8 objects and 7 links in payments and checkout"
    );
}

#[test]
fn the_partial_summary_does_not_count_the_dashed_box_as_an_object() {
    // provenance: mock `what` for partial: "8 objects, 6 links; Ingresses not readable". The
    // mock counts the dashed "not readable" box as the 8th object; the fixture has 7 real nodes
    // and the placeholder, and a box standing for a kind that could not be read is no object
    // (rule A1), so the words say 7. The 6 links and the missing kind are the mock's. Without the
    // Ingress, payments holds 4 objects and checkout 2, so payments is listed first.
    assert_eq!(
        words::summary(&fx::view_partial()),
        "7 objects and 6 links in payments and checkout; Ingresses not readable"
    );
}

#[test]
fn the_capped_summary_is_the_notices_own_figures() {
    // provenance: mock `what` for capped: "150 of 412 objects (262 hidden)".
    assert_eq!(
        words::summary(&fx::view_capped()),
        "150 of 412 objects (262 hidden)"
    );
}

#[test]
fn the_cap_banner_names_what_was_hidden() {
    // provenance: mock capped banner: "Showing 150 of 412 objects", "262 are hidden: 61
    // Deployments, 4 StatefulSets, 9 DaemonSets, 134 Services and 54 Ingresses" (the engine now
    // orders the hidden kinds as the mock does), "Every object that is not ready is shown."
    let mut h = harness(TopologyOutcome::View(fx::view_capped()), None);
    assert!(shown(&h, "Showing 150 of 412 objects"));
    // The counts sit behind the one-line banner's Details (UXR-P2).
    h.get_by_label("Details").click();
    h.run_steps(3);
    assert!(shown(
        &h,
        "262 are hidden: 61 Deployments, 4 StatefulSets, 9 DaemonSets, 134 Services and 54 Ingresses."
    ));
    assert!(shown(&h, "Every object that is not ready is shown."));
    assert!(!shown(&h, "More than 150 objects are not ready"));
}

#[test]
fn many_failing_says_some_not_ready_objects_are_hidden_too() {
    // provenance: mock capped2: "More than 150 objects are not ready, so some that are not
    // ready are hidden too: 38 of the hidden objects" and a way to Problems.
    let mut h = harness(TopologyOutcome::View(fx::view_capped_many_failing()), None);
    // The counts sit behind the one-line banner's Details (UXR-P2).
    h.get_by_label("Details").click();
    h.run_steps(3);
    assert!(shown(
        &h,
        "More than 150 objects are not ready, so some that are not ready are hidden too: 38 of the hidden objects."
    ));
    assert!(!shown(&h, "Every object that is not ready is shown."));
    assert!(shown(&h, "Problems"));
}

#[test]
fn the_partial_banner_names_the_kind_and_marks_the_missing_box() {
    // provenance: mock partial: "Incomplete: you cannot list Ingresses" and a dashed box where
    // the Ingress would be. The mock's two lines are "Ingresses" / "not readable" (`k` and `n` of
    // the partial state); the engine now words the card itself (`TopologyNode::lines`), so the
    // pin changed from the old fixed kind line "Not drawn Ingresses" to the mock's two lines.
    let h = harness(TopologyOutcome::View(fx::view_partial()), None);
    assert!(shown(&h, "Incomplete: you cannot list Ingresses"));
    assert!(shown(&h, "Ingresses not readable"));
    assert_eq!(
        words::partial_title(&fx::view_partial().graph.missing),
        "Incomplete: you cannot list Ingresses"
    );
}

#[test]
fn a_connecting_outcome_names_the_kinds_still_waited_for_and_claims_nothing_else() {
    // provenance: mock state "Topology: connecting": the card reads "Connecting to <context>",
    // "Still waiting for Ingresses and EndpointSlices." and says this is not an empty cluster;
    // no graph, no "No workloads" and no refusal card.
    let h = harness(
        TopologyOutcome::Connecting {
            waiting: vec!["Ingress".to_owned(), "EndpointSlice".to_owned()],
        },
        None,
    );
    // Wave 18: the region is a skeleton named for what is read; the kinds still waited for stay.
    assert!(shown(&h, "Loading the topology from staging-eu"));
    assert!(shown(&h, "Still waiting for Ingresses and EndpointSlices."));
    assert!(shown(&h, "This is not an empty cluster."));
    assert!(!shown(&h, "No workloads"));
    assert!(!shown(&h, "You cannot list workloads here"));
    assert!(!shown(&h, "Topology cannot be drawn here"));
}

#[test]
fn the_capped_box_says_hidden_over_the_count() {
    // provenance: mock capped state: the dashed box's lines are "Hidden" and "+ 262 more objects".
    let h = harness(TopologyOutcome::View(fx::view_capped()), None);
    assert!(shown(&h, "Hidden + 262 more objects"));
}

#[test]
fn a_kind_that_failed_for_another_reason_is_not_called_an_rbac_refusal() {
    // derived: the banner says "you cannot list" only when every missing kind was Forbidden
    // (rule A1: forbidden and failed are distinct results).
    let mut view = fx::view_partial();
    for m in &mut view.graph.missing {
        m.why = QueryErrorKind::ConnectionFailed;
    }
    assert_eq!(
        words::partial_title(&view.graph.missing),
        "Incomplete: Ingresses could not be read"
    );
    let lines = words::partial_lines(&view.graph.missing, &NamespaceScope::All);
    assert!(lines.iter().any(|l| l.contains("the connection failed")));
    assert!(!lines.iter().any(|l| l.contains("RBAC")));
}

#[test]
fn no_workloads_is_the_empty_state() {
    // provenance: mock empty: "No workloads in all namespaces" and the sentence about what
    // Topology draws.
    let h = harness(TopologyOutcome::NoWorkloads, None);
    assert!(shown(&h, "No workloads in all namespaces"));
    assert!(shown(
        &h,
        "Topology draws Deployments, StatefulSets and DaemonSets"
    ));
    assert!(!shown(&h, "You cannot list workloads here"));
}

#[test]
fn forbidden_workloads_are_the_no_access_panel_never_no_workloads() {
    // provenance: mock noaccess: "You cannot list workloads here", "This is an RBAC refusal, not
    // an empty cluster."
    let kinds = fx::inputs_workloads_forbidden().missing;
    let h = harness(TopologyOutcome::NoAccess { kinds }, None);
    assert!(shown(&h, "You cannot list workloads here"));
    assert!(shown(&h, "This is an RBAC refusal, not an empty cluster."));
    assert!(shown(&h, "Deployments, StatefulSets and DaemonSets"));
    assert!(!shown(&h, "No workloads"));
}

#[test]
fn workloads_that_failed_to_load_are_not_called_forbidden() {
    // derived: RBAC is said only when every kind was refused by RBAC (rule A1).
    let kinds = vec![
        MissingKind {
            kind: "Deployment".to_owned(),
            why: QueryErrorKind::Forbidden,
        },
        MissingKind {
            kind: "StatefulSet".to_owned(),
            why: QueryErrorKind::ConnectionFailed,
        },
    ];
    let h = harness(TopologyOutcome::NoAccess { kinds }, None);
    assert!(shown(&h, "Workloads could not be read here"));
    assert!(!shown(&h, "RBAC refusal"));
    assert!(shown(&h, "StatefulSets: the connection failed."));
}

#[test]
fn an_unsupported_engine_says_why() {
    let h = harness(
        TopologyOutcome::Unsupported {
            reason: "the engine says no".to_owned(),
        },
        None,
    );
    assert!(shown(&h, "Topology cannot be drawn here"));
    assert!(shown(&h, "the engine says no"));
}

#[test]
fn an_out_of_scope_node_is_a_dashed_card_without_a_ready_count() {
    // provenance: mock scoped rendering (SCREENS.topology, `S.ns.length` branch): a linked object
    // outside the scope becomes `{k:"Outside scope", c:"ext", rd:""}`, so it is dashed and has no
    // ready count. Hand-built from the ok view: the payments-gateway Service is outside scope.
    let mut view = fx::view_ok();
    for n in &mut view.graph.nodes {
        if n.id.0 == "svc-pg" {
            n.kind = NodeKind::OutOfScope;
        }
    }
    assert!(
        view.graph
            .nodes
            .iter()
            .any(|n| n.kind.is_dashed() && n.kind == NodeKind::OutOfScope)
    );
    // The hand edit above changes what the view holds, so its summary is worked out again:
    // 7 objects (the out-of-scope node is not one); payments 3 and checkout 3, tied, so by name.
    view.graph.summary =
        kubecortex_core::TopologySummary::of(&view.graph.nodes, view.graph.edges.len());
    assert_eq!(
        words::summary(&view),
        "7 objects and 7 links in checkout and payments; 1 linked object outside the scope"
    );
    let h = harness(TopologyOutcome::View(view), None);
    assert!(shown(&h, "Outside scope payments-gateway in payments"));
}

#[test]
fn a_back_edge_of_a_cycle_is_drawn_and_the_cards_are_all_there() {
    // The cycle view reverses one edge (index 3, ping's selector). Every card is drawn and no
    // "no place for" note appears: the reversed edge has both ends placed.
    let h = harness(TopologyOutcome::View(fx::view_cycle()), None);
    for label in [
        "Deployment ping",
        "Service pong",
        "Deployment pong",
        "Service ping",
    ] {
        assert!(shown(&h, label), "no card for {label}");
    }
    assert!(!shown(&h, "has no place for"));
}

#[test]
fn a_node_without_a_cell_is_reported_not_guessed() {
    // derived: a node the layout did not place is not drawn at a made-up place; the legend says
    // how many objects and links were left out.
    let mut view = fx::view_ok();
    view.layout.placed.retain(|p| p.node.0 != "ext");
    let h = harness(TopologyOutcome::View(view), None);
    assert!(!shown(&h, "External host ledger-db.example.com"));
    assert!(shown(
        &h,
        "The layout has no place for 1 objects and 1 links"
    ));
}

#[test]
fn resource_backends_are_counted_when_the_engine_counted_some() {
    // provenance: the mock's footer under state "Topology: Ingress rules to a resource backend"
    // says "2 Ingress rules send to a resource backend, which is not drawn."; the sentence
    // appears only when the engine's `resource_backends` is above zero (the ok state has none).
    assert!(!shown(
        &harness(TopologyOutcome::View(fx::view_ok()), None),
        "resource backend"
    ));
    let h = harness(TopologyOutcome::View(fx::view_resource_backends()), None);
    assert!(shown(
        &h,
        "2 Ingress rules send to a resource backend, which is not drawn."
    ));
}

#[test]
fn one_resource_backend_rule_reads_in_the_singular() {
    // derived: the mock words only the plural; with a count of one the verb agrees ("1 Ingress
    // rule sends"), plain English.
    let mut view = fx::view_ok();
    view.graph.resource_backends = 1;
    let h = harness(TopologyOutcome::View(view), None);
    assert!(shown(
        &h,
        "1 Ingress rule sends to a resource backend, which is not drawn."
    ));
}

#[test]
fn the_nodes_sit_where_the_mocks_positions_say() {
    // provenance: mock `tpos`: x = TOPO_L + L * (TOPO_W + TOPO_GAP) = 20 + L * 172, y = 24 + r *
    // 92, nodes 150 x 60. svc-pg is layer 3, row 1: x = 20 + 3 * 172 = 536, y = 24 + 92 = 116.
    let scale = Scale {
        k: 1.0,
        origin: Pos2::ZERO,
    };
    let r = scale.node(3, 1);
    assert_eq!(
        (r.min.x, r.min.y, r.width(), r.height()),
        (536.0, 116.0, 150.0, 60.0)
    );
    // and the drawing is 1030 units wide for six layers, the mock's viewBox width.
    assert_eq!(geometry::extent(6, 2).x, 1030.0);
}

#[test]
fn an_edge_leaves_the_right_middle_and_enters_the_left_middle_with_a_12_unit_stub() {
    // provenance: mock edge path "M x1 y1 C x1+12 y1, x2-12 y2, x2 y2" with x1 = source x + 150,
    // y = node y + 30, x2 = target x. dep-pg (layer 4, row 1) to ext (layer 5, row 1):
    // x1 = 20 + 4*172 + 150 = 858, y = 116 + 30 = 146; x2 = 20 + 5*172 = 880.
    let scale = Scale {
        k: 1.0,
        origin: Pos2::ZERO,
    };
    let points = geometry::edge_points(scale, scale.node(4, 1), scale.node(5, 1));
    assert_eq!(
        points,
        [
            pos2(858.0, 146.0),
            pos2(870.0, 146.0),
            pos2(868.0, 146.0),
            pos2(880.0, 146.0)
        ]
    );
}

#[test]
fn a_back_edge_leaves_from_below_instead_of_crossing_the_row() {
    // derived: an edge whose source is not left of its target would cross the cards between
    // them; it leaves and enters at the bottom edge (60 units below the top, plus a 40-unit
    // drop), source (layer 3, row 0) to target (layer 0, row 0).
    let scale = Scale {
        k: 1.0,
        origin: Pos2::ZERO,
    };
    let points = geometry::edge_points(scale, scale.node(3, 0), scale.node(0, 0));
    assert_eq!(points[0], pos2(20.0 + 3.0 * 172.0 + 75.0, 24.0 + 60.0));
    assert_eq!(points[3], pos2(20.0 + 75.0, 24.0 + 60.0));
    assert_eq!(points[1].y, 24.0 + 60.0 + 40.0);
}

#[test]
fn the_scale_stays_within_its_limits() {
    // derived: a pane narrower than the drawing shrinks it to no less than 0.6 (the canvas then
    // scrolls), and a very wide pane enlarges it to no more than 1.0 (Wave 19 U17: Fit is never
    // above 100%; it was 1.2).
    let extent = geometry::extent(6, 2);
    assert_eq!(Scale::fit(extent, 100.0, Pos2::ZERO).k, 0.6);
    assert_eq!(Scale::fit(extent, 10_000.0, Pos2::ZERO).k, 1.0);
    assert_eq!(Scale::fit(extent, 1030.0, Pos2::ZERO).k, 1.0);
}

#[test]
fn words_join_and_pluralise() {
    // derived: English plurals of the kind names the engine sends.
    assert_eq!(words::plural("Ingress"), "Ingresses");
    assert_eq!(words::plural("Service"), "Services");
    assert_eq!(words::plural("EndpointSlice"), "EndpointSlices");
    assert_eq!(words::join_and(&[]), "");
    assert_eq!(words::join_and(&["A".to_owned()]), "A");
    assert_eq!(
        words::join_and(&["A".to_owned(), "B".to_owned()]),
        "A and B"
    );
    assert_eq!(
        words::join_and(&["A".to_owned(), "B".to_owned(), "C".to_owned()]),
        "A, B and C"
    );
}

#[test]
fn the_pill_tone_is_the_engines() {
    // The panel's pill takes its colour from the node's tone: Bad for payments-gateway (mock
    // `c:"bad"`), Warn for fraud-score (`c:"warn"`).
    let view: TopologyView = fx::view_ok();
    let tone = |id: &str| {
        view.graph
            .nodes
            .iter()
            .find(|n| n.id.0 == id)
            .map(|n| PillTone::of(n.tone))
    };
    assert_eq!(tone("svc-pg"), Some(PillTone::Bad));
    assert_eq!(tone("svc-fs"), Some(PillTone::Warn));
}
