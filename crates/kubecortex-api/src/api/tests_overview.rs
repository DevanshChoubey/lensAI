//! Tests for the Overview's figures and the node use cells (rules A1, A8, C5). Expected values
//! come from the design mock (`NODES`, `KINDS`, `SECRETS`, the capacity note) or are derived by
//! hand in the test.
#![cfg(feature = "fixtures")]

use super::derived::Input;
use super::overview_capacity::capacity;
use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, KindSource, OverviewSources, Watch};
use crate::FixtureBackend;
use kubecortex_core::{
    Capacity, Cell, ContextId, CountState, ExcludedNode, Freshness, KindList, NamespaceScope,
    NodeReady, NodeRow, NodeUsage, Overview, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    ResultScope, Snapshot, Target, Tone,
};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

const NOT_READY_NODE: &str = "ip-10-4-1-90.example.internal";
const GIB: u64 = 1 << 30;

fn demo_api() -> Api {
    api_over(Arc::new(FixtureBackend::demo_dropping_after(
        Duration::from_hours(1),
    )))
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// The watches an Overview screen opens on a context.
struct Open {
    pods: Watch<kubecortex_core::PodRow>,
    deployments: Watch<kubecortex_core::DeploymentRow>,
    nodes: Watch<NodeRow>,
    events: Watch<kubecortex_core::EventRow>,
    kinds: Vec<(KindList, Watch<kubecortex_core::KindRow>)>,
    secrets: Watch<kubecortex_core::SecretRow>,
    scope: NamespaceScope,
}

const OVERVIEW_LISTS: [KindList; 6] = [
    KindList::StatefulSets,
    KindList::DaemonSets,
    KindList::Jobs,
    KindList::Services,
    KindList::Ingresses,
    KindList::ConfigMaps,
];

impl Open {
    fn on(api: &Api, context: &str) -> Self {
        let c = ctx(context);
        let scope = NamespaceScope::All;
        let open = Self {
            pods: api.watch_pods(&c, scope.clone()),
            deployments: api.watch_deployments(&c, scope.clone()),
            nodes: api.watch_nodes(&c),
            events: api.watch_events(&c, scope.clone(), None),
            kinds: OVERVIEW_LISTS
                .iter()
                .map(|l| (*l, api.watch_kind(&c, *l, scope.clone())))
                .collect(),
            secrets: api.watch_secrets(&c, scope.clone()),
            scope,
        };
        wait_until(|| open.all_answered());
        open
    }

    fn all_answered(&self) -> bool {
        self.pods.latest().is_some()
            && self.deployments.latest().is_some()
            && self.nodes.latest().is_some()
            && self.events.latest().is_some()
            && self.kinds.iter().all(|(_, w)| w.latest().is_some())
            && self.secrets.latest().is_some()
    }

    fn overview(
        &self,
        api: &Api,
        context: &str,
        metrics: Option<&QueryResult<Vec<NodeUsage>>>,
        version: Option<&QueryResult<String>>,
    ) -> Snapshot<Overview> {
        let kinds: Vec<KindSource<'_>> = self
            .kinds
            .iter()
            .map(|(list, watch)| KindSource {
                list: *list,
                watch,
                scope: &self.scope,
            })
            .collect();
        let sources = OverviewSources {
            pods: Some((&self.pods, &self.scope)),
            deployments: Some((&self.deployments, &self.scope)),
            nodes: Some(&self.nodes),
            events: Some(&self.events),
            kinds: &kinds,
            secrets: Some((&self.secrets, &self.scope)),
            metrics,
            version,
        };
        match api.overview(&ctx(context), &sources) {
            Some(QueryResult::Value(snapshot)) => snapshot,
            other => panic!("expected an overview value: {other:?}"),
        }
    }
}

#[test]
fn a_complete_overview_counts_every_card() {
    // provenance: the mock's NODES: of four nodes, three are Ready (one cordoned, still Ready)
    // and ip-10-4-1-90 is not. The mock's KINDS rows give the by-kind counts: statefulsets 2
    // (fraud-score 1/2 is not ready), daemonsets 2 (3 of 4 ready on both), jobs 4, services 4,
    // ingresses 3, configmaps 3; SECRETS has 3.
    let api = demo_api();
    let open = Open::on(&api, "staging-eu");
    let metrics = wait_ticket(api.node_metrics(&ctx("staging-eu")));
    let version = wait_ticket(api.server_version(&ctx("staging-eu")));
    let snapshot = open.overview(&api, "staging-eu", Some(&metrics), Some(&version));
    let overview = snapshot.value;

    let nodes = &overview.nodes_ready;
    assert_eq!(
        (nodes.have, nodes.of, nodes.state),
        (Some(3), Some(4), CountState::Counted)
    );
    assert_eq!(nodes.unmet, vec![NOT_READY_NODE.to_owned()]);
    assert_eq!(overview.pods_running.state, CountState::Counted);
    assert_eq!(overview.deployments_available.state, CountState::Counted);
    assert_eq!(overview.control_plane.as_deref(), Some("v1.34.2"));

    let by_kind: Vec<_> = overview
        .by_kind
        .iter()
        .filter(|k| !matches!(k.kind, ResourceKind::Pod | ResourceKind::Deployment))
        .map(|k| (k.kind, k.count, k.not_ready, k.state))
        .collect();
    let counted = CountState::Counted;
    assert_eq!(
        by_kind,
        vec![
            (ResourceKind::StatefulSet, Some(2), Some(1), counted),
            // Only node-exporter has a pod on the unreachable node.
            (ResourceKind::DaemonSet, Some(2), Some(1), counted),
            (ResourceKind::Job, Some(4), None, counted),
            (ResourceKind::Service, Some(4), None, counted),
            (ResourceKind::Ingress, Some(3), None, counted),
            (ResourceKind::ConfigMap, Some(3), None, counted),
            (ResourceKind::Secret, Some(3), None, counted),
        ]
    );
}

#[test]
fn a_card_not_yet_watched_is_loading_never_zero() {
    // provenance: derived from rule A1: a watch the screen has not opened has no figure; the
    // card says Loading and holds no number.
    let api = demo_api();
    let nodes = api.watch_nodes(&ctx("staging-eu"));
    wait_until(|| nodes.latest().is_some());
    let sources = OverviewSources {
        nodes: Some(&nodes),
        ..OverviewSources::default()
    };
    let Some(QueryResult::Value(snapshot)) = api.overview(&ctx("staging-eu"), &sources) else {
        panic!("nodes alone should be enough for a first overview");
    };
    let overview = snapshot.value;
    assert_eq!(overview.nodes_ready.state, CountState::Counted);
    for card in [&overview.pods_running, &overview.deployments_available] {
        assert_eq!(
            (card.have, card.of, card.state),
            (None, None, CountState::Loading)
        );
    }
    assert!(
        overview
            .by_kind
            .iter()
            .all(|k| k.count.is_none() && k.state == CountState::Loading)
    );
    assert_eq!(
        overview.control_plane, None,
        "no version yet is not an empty version"
    );
    assert!(
        overview.capacity.is_none(),
        "no metrics answer yet: nothing to show"
    );
}

#[test]
fn a_forbidden_list_is_forbidden_not_zero() {
    // provenance: derived from rule A1; the prod-payments script forbids listing nodes, so the
    // card is Forbidden with no number, and the result names what is missing.
    let api = demo_api();
    let c = ctx("prod-payments");
    let (pods, nodes) = (api.watch_pods(&c, NamespaceScope::All), api.watch_nodes(&c));
    wait_until(|| pods.latest().is_some() && nodes.latest().is_some());
    let scope = NamespaceScope::All;
    let sources = OverviewSources {
        pods: Some((&pods, &scope)),
        nodes: Some(&nodes),
        ..OverviewSources::default()
    };
    let Some(QueryResult::Value(snapshot)) = api.overview(&c, &sources) else {
        panic!("expected an overview value");
    };
    let card = &snapshot.value.nodes_ready;
    assert_eq!(
        (card.have, card.of, card.state),
        (None, None, CountState::Forbidden)
    );
    assert!(
        matches!(snapshot.scope, ResultScope::Partial { .. }),
        "{:?}",
        snapshot.scope
    );
}

#[test]
fn a_narrowed_scope_makes_a_count_partial() {
    // provenance: derived from rule A1: a count over one namespace is a lower bound, not the
    // cluster's total.
    let api = demo_api();
    let c = ctx("staging-eu");
    let one = NamespaceScope::One("payments".to_owned());
    let pods = api.watch_pods(&c, one.clone());
    let nodes = api.watch_nodes(&c);
    wait_until(|| pods.latest().is_some() && nodes.latest().is_some());
    let sources = OverviewSources {
        pods: Some((&pods, &one)),
        nodes: Some(&nodes),
        ..OverviewSources::default()
    };
    let Some(QueryResult::Value(snapshot)) = api.overview(&c, &sources) else {
        panic!("expected an overview value");
    };
    assert_eq!(snapshot.value.pods_running.state, CountState::Partial);
    assert_eq!(snapshot.value.nodes_ready.state, CountState::Counted);
}

fn staging_nodes() -> Vec<NodeRow> {
    crate::fixture_backend::demo_nodes()
}

fn usage_at(rows: &[(&str, u64, u64)]) -> Snapshot<Vec<NodeUsage>> {
    let at = UNIX_EPOCH + Duration::from_secs(1_000);
    Snapshot {
        value: rows
            .iter()
            .map(|(n, cpu, mem)| NodeUsage {
                node: (*n).to_owned(),
                cpu_millis: *cpu,
                memory_bytes: *mem,
                at,
            })
            .collect(),
        freshness: Freshness::Snapshot { at },
        scope: ResultScope::Complete,
    }
}

fn node_snapshot(nodes: Vec<NodeRow>) -> QueryResult<Vec<NodeRow>> {
    QueryResult::Value(Snapshot {
        value: nodes,
        freshness: Freshness::Live,
        scope: ResultScope::Complete,
    })
}

#[test]
fn capacity_leaves_out_the_not_ready_node_and_names_it() {
    // provenance: the mock's capacity note: "The NotReady node's capacity is left out and named
    // here: ip-10-4-1-90". Three counted nodes at 4 CPU and 16 GiB (the mock's NODES): allocatable
    // 3 x 4000 = 12000 m and 3 x 16 GiB = 51539607552 B. Use is the mock's cpu 2650 + 3720 + 410
    // = 6780 m, and memory 11.2 + 14.6 + 3.1 GiB rounded to KiB, summed by hand.
    let mut nodes = staging_nodes();
    for node in &mut nodes {
        if node.name == NOT_READY_NODE {
            node.ready = NodeReady::NotReady;
        }
    }
    let usage = usage_at(&[
        ("ip-10-4-1-21.example.internal", 2650, 11_744_051 * 1024),
        ("ip-10-4-2-57.example.internal", 3720, 15_309_210 * 1024),
        ("ip-10-4-3-08.example.internal", 410, 3_250_586 * 1024),
    ]);
    let nodes = node_snapshot(nodes);
    let metrics = QueryResult::Value(usage);
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    let Capacity {
        cpu_used_millis,
        cpu_allocatable_millis,
        memory_used_bytes,
        memory_allocatable_bytes,
        nodes_counted,
        excluded,
        ..
    } = result.value;
    assert_eq!(cpu_used_millis, 6_780);
    assert_eq!(cpu_allocatable_millis, 12_000);
    assert_eq!(memory_used_bytes, 31_031_139_328);
    assert_eq!(memory_allocatable_bytes, 3 * 16 * GIB);
    assert_eq!(nodes_counted, 3);
    assert_eq!(
        excluded,
        vec![ExcludedNode {
            node: NOT_READY_NODE.to_owned(),
            ready: NodeReady::NotReady
        }]
    );
}

#[test]
fn capacity_also_leaves_out_a_node_whose_state_is_unknown() {
    // provenance: derived from the same note: a node whose kubelet stopped posting status
    // (ready: Unknown, as the staging fixture models the mock's NotReady node) is not counted
    // either, and is named with its real state.
    let nodes = node_snapshot(staging_nodes());
    let metrics = QueryResult::Value(usage_at(&[("ip-10-4-1-21.example.internal", 1, 1)]));
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    assert!(
        result
            .value
            .excluded
            .iter()
            .any(|e| e.node == NOT_READY_NODE && e.ready == NodeReady::Unknown)
    );
}

#[test]
fn a_ready_node_with_no_sample_makes_capacity_partial_naming_it() {
    // provenance: derived from rule A1: a counted node with no usage sample is named, not
    // counted as zero use.
    let nodes = node_snapshot(staging_nodes());
    let metrics = QueryResult::Value(usage_at(&[
        ("ip-10-4-1-21.example.internal", 100, GIB),
        ("ip-10-4-2-57.example.internal", 100, GIB),
    ]));
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    let ResultScope::Partial { missing } = &result.scope else {
        panic!("expected a partial scope");
    };
    assert!(
        missing
            .iter()
            .any(|m| m.contains("ip-10-4-3-08") && m.contains("no usage sample")),
        "{missing:?}"
    );
    assert_eq!(result.value.nodes_counted, 2);
}

#[test]
fn no_metrics_server_is_unsupported_capacity_and_unknown_cells() {
    // provenance: the spec: "metrics absent = Unsupported 'no metrics server'". prod-payments'
    // script has no metrics. Every node cell is Unknown naming the reason, never 0 or empty.
    let api = demo_api();
    let metrics = wait_ticket(api.node_metrics(&ctx("prod-payments")));
    let QueryResult::Unsupported { reason } = &metrics else {
        panic!("expected unsupported: {metrics:?}");
    };
    assert_eq!(reason, "no metrics server");
    let nodes = node_snapshot(staging_nodes());
    let Some(QueryResult::Unsupported { reason }) =
        capacity(&Input::Result(&nodes), Some(&metrics))
    else {
        panic!("expected unsupported capacity");
    };
    assert_eq!(reason, "no metrics server");
    let QueryResult::Value(rows) = &nodes else {
        panic!()
    };
    let cells = Api::node_usage(&rows.value, &metrics);
    assert_eq!(cells.len(), 4);
    for cell in cells.values() {
        let unknown = Cell::Unknown {
            reason: "no metrics server".to_owned(),
        };
        assert_eq!((&cell.cpu, &cell.memory), (&unknown, &unknown));
    }
}

#[test]
fn node_usage_cells_show_use_with_a_percent_and_a_tone() {
    // provenance: the mock's NODES and its tone thresholds in the spec (warn from 80 percent,
    // bad from 90): cpu 2650 of 4000 is 66 percent (floor of 66.25) so Ok; 3720 of 4000 is 93 so
    // Bad; 410 of 4000 is 10 so Ok. Memory 14.6 GiB of 16 is 91 so Bad.
    let nodes = staging_nodes();
    let metrics = QueryResult::Value(usage_at(&[
        ("ip-10-4-1-21.example.internal", 2650, 11_744_051 * 1024),
        ("ip-10-4-2-57.example.internal", 3720, 15_309_210 * 1024),
        ("ip-10-4-3-08.example.internal", 410, 3_250_586 * 1024),
    ]));
    let cells = Api::node_usage(&nodes, &metrics);
    let cpu = |n: &str| cells[n].cpu.clone();
    assert_eq!(
        cpu("ip-10-4-1-21.example.internal"),
        Cell::Status {
            tone: Tone::Ok,
            label: "2650m (66%)".to_owned()
        }
    );
    assert_eq!(
        cpu("ip-10-4-2-57.example.internal"),
        Cell::Status {
            tone: Tone::Bad,
            label: "3720m (93%)".to_owned()
        }
    );
    assert_eq!(
        cpu("ip-10-4-3-08.example.internal"),
        Cell::Status {
            tone: Tone::Ok,
            label: "410m (10%)".to_owned()
        }
    );
    assert_eq!(
        cells["ip-10-4-2-57.example.internal"].memory,
        Cell::Status {
            tone: Tone::Bad,
            label: "14.6 GiB (91%)".to_owned()
        }
    );
    assert_eq!(
        cells[NOT_READY_NODE].cpu,
        Cell::Unknown {
            reason: "metrics-server has no sample for this node".to_owned()
        },
        "a node with no sample is unknown, not zero"
    );
}

#[test]
fn a_failed_metrics_read_is_unknown_cells_naming_the_error() {
    // provenance: derived from rule A1: a failed read is never zero use.
    let metrics: QueryResult<Vec<NodeUsage>> = QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ctx("c"),
            namespace: None,
            kind: "NodeMetrics".to_owned(),
            name: None,
        },
        message: "nodes.metrics.k8s.io is forbidden".to_owned(),
    });
    let cells = Api::node_usage(&staging_nodes(), &metrics);
    for cell in cells.values() {
        let Cell::Unknown { reason } = &cell.cpu else {
            panic!("{cell:?}")
        };
        assert!(reason.contains("forbidden"), "{reason}");
    }
}

#[test]
fn the_overview_version_and_capacity_follow_the_answers_it_is_given() {
    // provenance: derived from rule A1: an Unsupported version is no control plane, not an
    // empty string; Unsupported metrics is Unsupported capacity.
    let api = demo_api();
    let c = ctx("prod-payments");
    let pods = api.watch_pods(&c, NamespaceScope::All);
    wait_until(|| pods.latest().is_some());
    let scope = NamespaceScope::All;
    let metrics = wait_ticket(api.node_metrics(&c));
    let version = wait_ticket(api.server_version(&c));
    assert!(matches!(&version, QueryResult::Value(v) if v.value == "v1.33.7"));
    let sources = OverviewSources {
        pods: Some((&pods, &scope)),
        metrics: Some(&metrics),
        version: Some(&version),
        ..OverviewSources::default()
    };
    let Some(QueryResult::Value(snapshot)) = api.overview(&c, &sources) else {
        panic!("expected an overview value");
    };
    let overview = snapshot.value;
    assert_eq!(overview.control_plane.as_deref(), Some("v1.33.7"));
    assert!(matches!(
        overview.capacity,
        Some(QueryResult::Unsupported { .. })
    ));
}

#[test]
fn capacity_carries_the_percent_rounded_half_up_and_a_tone() {
    // provenance: the mock's capacity panel: `Math.round(6780 / 12000 * 100)` is 57 (56.5 rounds
    // half up) and `Math.round(28.9 / 48 * 100)` is 60 (60.2). Memory here is 31031139328 B of
    // 3 x 16 GiB (51539607552 B): 60.208 percent, so 60. Both are under 80 percent, so `Ok`.
    let mut nodes = staging_nodes();
    for node in &mut nodes {
        if node.name == NOT_READY_NODE {
            node.ready = NodeReady::NotReady;
        }
    }
    let usage = usage_at(&[
        ("ip-10-4-1-21.example.internal", 2650, 11_744_051 * 1024),
        ("ip-10-4-2-57.example.internal", 3720, 15_309_210 * 1024),
        ("ip-10-4-3-08.example.internal", 410, 3_250_586 * 1024),
    ]);
    let nodes = node_snapshot(nodes);
    let metrics = QueryResult::Value(usage);
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    let c = result.value;
    assert_eq!((c.cpu_percent, c.memory_percent), (Some(57), Some(60)));
    assert_eq!((c.cpu_tone, c.memory_tone), (Tone::Ok, Tone::Ok));
}

/// Capacity over the one ready node `ip-10-4-1-21` (4000 m, 16 GiB allocatable) with `cpu` m and
/// `memory` bytes in use.
fn one_node_capacity(cpu: u64, memory: u64) -> Capacity {
    let nodes = node_snapshot(staging_nodes());
    let metrics = QueryResult::Value(usage_at(&[("ip-10-4-1-21.example.internal", cpu, memory)]));
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    result.value
}

#[test]
fn capacity_rounds_half_up_and_picks_its_tone_from_the_exact_ratio() {
    // provenance: derived by hand over 4000 m allocatable. 500 m is 12.5 percent, which rounds
    // half up to 13. The tone thresholds are the node cells' (warn from 80 percent, bad from 90),
    // compared exactly: 3200 m is exactly 80 percent (Warn) and 3199 m is 79.975 percent, which
    // rounds to 80 for the ring's label but is still under the threshold (Ok); likewise 3600 m is
    // exactly 90 percent (Bad) and 3599 m is 89.975 percent (Warn).
    let gib = 1 << 30;
    let at = |cpu| one_node_capacity(cpu, 8 * gib);
    assert_eq!(at(500).cpu_percent, Some(13));
    assert_eq!(at(3199).cpu_percent, Some(80));
    for (cpu, percent, tone) in [
        (3199, 80, Tone::Ok),
        (3200, 80, Tone::Warn),
        (3599, 90, Tone::Warn),
        (3600, 90, Tone::Bad),
        (4400, 110, Tone::Bad),
    ] {
        let c = at(cpu);
        assert_eq!(
            (c.cpu_percent, c.cpu_tone),
            (Some(percent), tone),
            "{cpu} m"
        );
    }
    // 8 GiB of 16 GiB is 50 percent.
    let c = at(0);
    assert_eq!((c.cpu_percent, c.cpu_tone), (Some(0), Tone::Ok));
    assert_eq!((c.memory_percent, c.memory_tone), (Some(50), Tone::Ok));
}

#[test]
fn capacity_with_no_allocatable_has_no_percent_and_an_idle_tone() {
    // provenance: derived from rule A1: a share of 0 allocatable is not a number (no division by
    // zero, no 0 percent), so there is no percent and no verdict.
    let mut nodes = staging_nodes();
    for node in &mut nodes {
        if node.name == "ip-10-4-1-21.example.internal" {
            node.allocatable_cpu_millis = Some(0);
            node.allocatable_memory_bytes = Some(0);
        }
    }
    let nodes = node_snapshot(nodes);
    let metrics = QueryResult::Value(usage_at(&[("ip-10-4-1-21.example.internal", 5, 5)]));
    let Some(QueryResult::Value(result)) = capacity(&Input::Result(&nodes), Some(&metrics)) else {
        panic!("expected a capacity value");
    };
    let c = result.value;
    assert_eq!((c.cpu_percent, c.memory_percent), (None, None));
    assert_eq!((c.cpu_tone, c.memory_tone), (Tone::Idle, Tone::Idle));
}

#[test]
fn the_cards_and_by_kind_rows_carry_the_tones_the_mock_paints() {
    // provenance: the mock's overview: "Nodes ready 3 / 4" and "Pods running" icons are `sic bad`,
    // "Deployments available" is `sic warn`; the by-kind table paints a non-zero not-ready
    // figure `st bad` and a zero or absent one muted (`<span class="muted">0</span>`).
    let api = demo_api();
    let open = Open::on(&api, "staging-eu");
    let metrics = wait_ticket(api.node_metrics(&ctx("staging-eu")));
    let version = wait_ticket(api.server_version(&ctx("staging-eu")));
    let overview = open
        .overview(&api, "staging-eu", Some(&metrics), Some(&version))
        .value;
    assert_eq!(overview.nodes_ready.tone, Tone::Bad);
    assert_eq!(overview.pods_running.tone, Tone::Bad);
    assert_eq!(overview.deployments_available.tone, Tone::Warn);
    for count in &overview.by_kind {
        let want = match count.not_ready {
            Some(n) if n > 0 => Tone::Bad,
            Some(_) | None => Tone::Idle,
        };
        assert_eq!(count.not_ready_tone, want, "{}", count.kind);
    }
    // The fixture has statefulsets (1 not ready) and no kind with 0 not ready and Some: the
    // zero case is covered below on a count of nothing short.
    let statefulsets = overview
        .by_kind
        .iter()
        .find(|k| k.kind == ResourceKind::StatefulSet);
    assert_eq!(statefulsets.map(|k| k.not_ready_tone), Some(Tone::Bad));
    let configmaps = overview
        .by_kind
        .iter()
        .find(|k| k.kind == ResourceKind::ConfigMap);
    assert_eq!(configmaps.map(|k| k.not_ready_tone), Some(Tone::Idle));
}

#[test]
fn a_count_with_nothing_short_is_ok_and_one_without_a_verdict_is_idle() {
    // provenance: derived from rule A1 and the card contract: Ok only for a complete count with
    // nothing unmet; a lower bound, a missing number and a refusal give no verdict (Idle).
    let api = demo_api();
    let nodes = api.watch_nodes(&ctx("staging-eu"));
    wait_until(|| nodes.latest().is_some());
    let sources = OverviewSources {
        nodes: Some(&nodes),
        ..OverviewSources::default()
    };
    let Some(QueryResult::Value(snapshot)) = api.overview(&ctx("staging-eu"), &sources) else {
        panic!("nodes alone should be enough for a first overview");
    };
    let overview = snapshot.value;
    // Not watched yet: no number, no verdict.
    assert_eq!(overview.pods_running.tone, Tone::Idle);
    assert_eq!(overview.deployments_available.tone, Tone::Idle);
    assert!(
        overview
            .by_kind
            .iter()
            .all(|k| k.not_ready_tone == Tone::Idle)
    );
    // A complete list with every node ready is Ok: only the ready nodes of the fixture.
    let ready_only = super::overview_counts::nodes_ready(&Input::Result(&node_snapshot(
        staging_nodes()
            .into_iter()
            .filter(|n| n.ready == NodeReady::Ready)
            .collect(),
    )));
    assert_eq!((ready_only.unmet.len(), ready_only.tone), (0, Tone::Ok));
}

#[test]
fn node_usage_cells_carry_the_percent_they_show_as_the_sort_key() {
    // provenance: the mock's NODES over 4000 m and 16 GiB allocatable, rounded down as the labels
    // show them: 2650 m is 66, 3720 m is 93, 410 m is 10 percent; 14.6 GiB is 91 percent. A node
    // with no sample has no percent.
    let nodes = staging_nodes();
    let metrics = QueryResult::Value(usage_at(&[
        ("ip-10-4-1-21.example.internal", 2650, 11_744_051 * 1024),
        ("ip-10-4-2-57.example.internal", 3720, 15_309_210 * 1024),
        ("ip-10-4-3-08.example.internal", 410, 3_250_586 * 1024),
    ]));
    let cells = Api::node_usage(&nodes, &metrics);
    let cpu = |n: &str| cells[n].cpu_percent;
    assert_eq!(cpu("ip-10-4-1-21.example.internal"), Some(66));
    assert_eq!(cpu("ip-10-4-2-57.example.internal"), Some(93));
    assert_eq!(cpu("ip-10-4-3-08.example.internal"), Some(10));
    assert_eq!(
        cells["ip-10-4-2-57.example.internal"].memory_percent,
        Some(91)
    );
    assert_eq!(cells[NOT_READY_NODE].cpu_percent, None);
    assert_eq!(cells[NOT_READY_NODE].memory_percent, None);
}
