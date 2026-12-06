//! The mock's phase 2 Prometheus data on `staging-eu` (Wave 17): pod network and filesystem I/O,
//! node and claim series, what `kube_pod_owner` says owns each pod, and the workloads and claims
//! as the API resolves them. Every level here has no wobble (swing 0), so a test can derive the
//! latest value by hand. Fictional (rule E7).

use super::metrics::FixtureSeries;
use kubecortex_core::{
    ClaimPhase, ContextId, MetricQuery, ObjectRef, PodOwnerKind, PodPhase, PvcFacts, ResourceKind,
    WorkloadOwners, WorkloadPod, WorkloadResolution,
};
use std::collections::BTreeMap;

pub(super) const KIB: i64 = 1024;
pub(super) const MIB: i64 = 1024 * KIB;
pub(super) const GIB: i64 = 1024 * MIB;
const MIN: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// The nodes of `staging-eu`.
pub(super) const NODE_1_21: &str = "ip-10-4-1-21.example.internal";
/// The mock's selected node (`nodes:1`).
pub(super) const NODE_2_57: &str = "ip-10-4-2-57.example.internal";
/// The third Ready node.
pub(super) const NODE_3_08: &str = "ip-10-4-3-08.example.internal";
/// The `NotReady` node that joined two days ago (`nodes:3`).
pub(super) const NODE_1_90: &str = "ip-10-4-1-90.example.internal";

fn key(namespace: &str, name: &str) -> (String, String) {
    (namespace.to_owned(), name.to_owned())
}

fn since(mut s: FixtureSeries, ago: Option<u64>) -> FixtureSeries {
    s.since_ago = ago;
    s
}

/// A pod's network (eth0 rx and tx) and filesystem I/O (read and write), in bytes per second.
pub(super) fn pod_io(
    rx: i64,
    tx: i64,
    read: i64,
    write: i64,
    ago: Option<u64>,
) -> Vec<FixtureSeries> {
    vec![
        since(
            FixtureSeries::keyed(MetricQuery::NetRx, "interface", "eth0", rx, 0),
            ago,
        ),
        since(
            FixtureSeries::keyed(MetricQuery::NetTx, "interface", "eth0", tx, 0),
            ago,
        ),
        since(
            FixtureSeries::keyed(MetricQuery::PodFsRead, "", "", read, 0),
            ago,
        ),
        since(
            FixtureSeries::keyed(MetricQuery::PodFsWrite, "", "", write, 0),
            ago,
        ),
    ]
}

/// One node's history: CPU used (millicores), memory available, free bytes per mountpoint and
/// the pod count.
pub(super) fn node(
    cpu: i64,
    available: i64,
    mounts: &[(&str, i64)],
    pods: i64,
    ago: Option<u64>,
) -> Vec<FixtureSeries> {
    let mut all = vec![
        since(
            FixtureSeries::keyed(MetricQuery::CpuUsed, "", "", cpu, 0),
            ago,
        ),
        since(
            FixtureSeries::keyed(MetricQuery::MemAvailable, "", "", available, 0),
            ago,
        ),
        since(
            FixtureSeries::keyed(MetricQuery::PodCount, "", "", pods, 0),
            ago,
        ),
    ];
    for (mount, free) in mounts {
        all.push(since(
            FixtureSeries::keyed(MetricQuery::FsFree, "mountpoint", mount, *free, 0),
            ago,
        ));
    }
    all
}

/// The nodes' history. ip-10-4-2-57: 1240m used, 6400 MiB available, `/` 41 GiB 330 MiB free
/// (shown 41.3 GiB, rounded down), `/var/lib/kubelet` 18 GiB 900 MiB free (shown 18.8 GiB), 23
/// pods. ip-10-4-1-90 joined 2 days ago.
pub(super) fn node_series() -> BTreeMap<String, Vec<FixtureSeries>> {
    BTreeMap::from([
        (
            NODE_1_21.to_owned(),
            node(980, 7_100 * MIB, &[("/", 52 * GIB)], 19, None),
        ),
        (
            NODE_2_57.to_owned(),
            node(
                1_240,
                6_400 * MIB,
                &[
                    ("/", 41 * GIB + 330 * MIB),
                    ("/var/lib/kubelet", 18 * GIB + 900 * MIB),
                ],
                23,
                None,
            ),
        ),
        (
            NODE_3_08.to_owned(),
            node(1_610, 4_200 * MIB, &[("/", 33 * GIB)], 21, None),
        ),
        (
            NODE_1_90.to_owned(),
            node(310, 13_000 * MIB, &[("/", 88 * GIB)], 4, Some(2 * DAY)),
        ),
    ])
}

/// The claims' history: data-fraud-score-0 uses 7.25 GiB (shown 7.3, rounded up) of a
/// 20 957 446 144-byte filesystem (19.518... GiB, shown 19.5, rounded down).
pub(super) fn pvc_series() -> BTreeMap<(String, String), Vec<FixtureSeries>> {
    BTreeMap::from([(
        key("payments", "data-fraud-score-0"),
        vec![
            FixtureSeries::keyed(MetricQuery::VolumeUsedBytes, "", "", 7 * GIB + 256 * MIB, 0),
            FixtureSeries::keyed(MetricQuery::VolumeCapacityBytes, "", "", 20_957_446_144, 0),
        ],
    )])
}

/// The checkout canary's pod: its name starts with `checkout-api-`, but a different `ReplicaSet`
/// owns it, so it must never appear on the checkout-api Deployment.
pub(super) const CANARY_POD: &str = "checkout-api-canary-5b7d9c-q8zt1";
/// A pod of a `ReplicaSet` that no longer exists (not one of `checkout-api`'s owners).
pub(super) const GONE_RS_POD: &str = "checkout-api-5d6c7b8a9-zz1kq";

/// What `kube_pod_owner` says owns each pod.
pub(super) fn pod_owner() -> BTreeMap<(String, String), (PodOwnerKind, String)> {
    let rs = |name: &str| (PodOwnerKind::ReplicaSet, name.to_owned());
    BTreeMap::from([
        (
            key("checkout", "checkout-api-7d9f8c6b5-2xkqp"),
            rs("checkout-api-7d9f8c6b5"),
        ),
        (
            key("checkout", "checkout-api-7d9f8c6b5-9wq4m"),
            rs("checkout-api-7d9f8c6b5"),
        ),
        (
            key("checkout", CANARY_POD),
            rs("checkout-api-canary-5b7d9c"),
        ),
        (key("checkout", GONE_RS_POD), rs("checkout-api-5d6c7b8a9")),
        (
            key("checkout", "cart-worker-5c8b7f9d4-hh2lz"),
            rs("cart-worker-5c8b7f9d4"),
        ),
        (
            key("payments", "payments-gateway-66b4d7c8f-lm5sd"),
            rs("payments-gateway-66b4d7c8f"),
        ),
        (
            key("payments", "payments-gateway-66b4d7c8f-x2v9p"),
            rs("payments-gateway-66b4d7c8f"),
        ),
        (
            key("payments", "fraud-score-0"),
            (PodOwnerKind::StatefulSet, "fraud-score".to_owned()),
        ),
        (
            key("payments", "fraud-score-1"),
            (PodOwnerKind::StatefulSet, "fraud-score".to_owned()),
        ),
        (
            key("monitoring", "node-exporter-4xk2p"),
            (PodOwnerKind::DaemonSet, "node-exporter".to_owned()),
        ),
        (
            key("monitoring", "node-exporter-7hn3d"),
            (PodOwnerKind::DaemonSet, "node-exporter".to_owned()),
        ),
        (
            key("monitoring", "node-exporter-b9qw6"),
            (PodOwnerKind::DaemonSet, "node-exporter".to_owned()),
        ),
        (
            key("monitoring", "node-exporter-m2zt8"),
            (PodOwnerKind::DaemonSet, "node-exporter".to_owned()),
        ),
    ])
}

/// The decoys' and the phase 2 pods' container history (whole-pod levels, no wobble).
pub(super) fn extra_pod_series() -> Vec<((String, String), Vec<FixtureSeries>)> {
    let level = |q, c: &str, v| FixtureSeries::level(q, c, v, 0);
    let pod = |c: &str, cpu: i64, mem_mib: i64, ago: Option<u64>| {
        vec![
            since(level(MetricQuery::CpuUsage, c, cpu), ago),
            since(level(MetricQuery::MemoryWorkingSet, c, mem_mib * MIB), ago),
            since(level(MetricQuery::Restarts, c, 0), ago),
        ]
    };
    vec![
        (key("checkout", CANARY_POD), pod("api", 900, 900, None)),
        (
            key("checkout", GONE_RS_POD),
            pod("api", 700, 700, Some(3 * HOUR)),
        ),
        (
            key("payments", "fraud-score-0"),
            pod("scorer", 420, 1_100, None),
        ),
        (
            key("monitoring", "node-exporter-4xk2p"),
            pod("node-exporter", 12, 24, None),
        ),
        (
            key("monitoring", "node-exporter-7hn3d"),
            pod("node-exporter", 14, 26, None),
        ),
        (
            key("monitoring", "node-exporter-b9qw6"),
            pod("node-exporter", 11, 23, None),
        ),
        (
            key("monitoring", "node-exporter-m2zt8"),
            pod("node-exporter", 9, 21, Some(2 * DAY))
                .into_iter()
                .map(|mut s| {
                    // It stopped reporting when its node went NotReady, 40 minutes ago.
                    s.gaps_ago = vec![(40 * MIN, 0)];
                    s
                })
                .collect(),
        ),
    ]
}

/// metrics-server "now" for the phase 2 pods (the `NotReady` node's pod has none).
pub(super) fn extra_usage() -> Vec<((String, String), (u64, u64))> {
    vec![
        (key("payments", "fraud-score-0"), (410, 1_090 * 1_048_576)),
        (
            key("monitoring", "node-exporter-4xk2p"),
            (12, 24 * 1_048_576),
        ),
        (
            key("monitoring", "node-exporter-7hn3d"),
            (13, 25 * 1_048_576),
        ),
        (
            key("monitoring", "node-exporter-b9qw6"),
            (11, 23 * 1_048_576),
        ),
    ]
}

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn object(kind: ResourceKind, namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: Some(namespace.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn running(name: &str, node: &str) -> WorkloadPod {
    WorkloadPod {
        name: name.to_owned(),
        phase: PodPhase::Running,
        node: Some(node.to_owned()),
    }
}

fn resolution(
    kind: ResourceKind,
    namespace: &str,
    name: &str,
    owner_kind: PodOwnerKind,
    owners: &[&str],
    pods: Vec<WorkloadPod>,
) -> ((String, String), WorkloadResolution) {
    (
        key(namespace, name),
        WorkloadResolution {
            owners: WorkloadOwners {
                workload: object(kind, namespace, name),
                owner_kind,
                owners: owners.iter().map(|o| (*o).to_owned()).collect(),
            },
            pods,
        },
    )
}

/// The workloads as the API resolves them (owners by controller uid, then their pods).
/// `checkout-api`'s previous `ReplicaSet` is scaled to zero and still exists; the decoys' owners are
/// not among its owners.
pub(super) fn workloads() -> BTreeMap<(String, String), WorkloadResolution> {
    BTreeMap::from([
        resolution(
            ResourceKind::Deployment,
            "checkout",
            "checkout-api",
            PodOwnerKind::ReplicaSet,
            &["checkout-api-6c8d4b7f2", "checkout-api-7d9f8c6b5"],
            vec![
                running("checkout-api-7d9f8c6b5-2xkqp", NODE_1_21),
                running("checkout-api-7d9f8c6b5-9wq4m", NODE_2_57),
            ],
        ),
        resolution(
            ResourceKind::Deployment,
            "payments",
            "payments-gateway",
            PodOwnerKind::ReplicaSet,
            &["payments-gateway-5f8c9d7b6", "payments-gateway-66b4d7c8f"],
            vec![
                running("payments-gateway-66b4d7c8f-lm5sd", NODE_2_57),
                running("payments-gateway-66b4d7c8f-x2v9p", NODE_1_21),
            ],
        ),
        resolution(
            ResourceKind::StatefulSet,
            "payments",
            "fraud-score",
            PodOwnerKind::StatefulSet,
            &["fraud-score"],
            vec![
                running("fraud-score-0", NODE_3_08),
                WorkloadPod {
                    name: "fraud-score-1".to_owned(),
                    phase: PodPhase::Pending,
                    node: None,
                },
            ],
        ),
        resolution(
            ResourceKind::DaemonSet,
            "monitoring",
            "node-exporter",
            PodOwnerKind::DaemonSet,
            &["node-exporter"],
            vec![
                running("node-exporter-4xk2p", NODE_1_21),
                running("node-exporter-7hn3d", NODE_2_57),
                running("node-exporter-b9qw6", NODE_3_08),
                running("node-exporter-m2zt8", NODE_1_90),
            ],
        ),
    ])
}

/// The claims as the API has them.
pub(super) fn claims() -> BTreeMap<(String, String), PvcFacts> {
    let claim = |name: &str, phase, volume: Option<&str>| {
        (
            key("payments", name),
            PvcFacts {
                claim: object(ResourceKind::PersistentVolumeClaim, "payments", name),
                phase,
                requested: Some("20Gi".to_owned()),
                volume: volume.map(str::to_owned),
            },
        )
    };
    BTreeMap::from([
        claim(
            "data-fraud-score-0",
            ClaimPhase::Bound,
            Some("pvc-3f2a91c0"),
        ),
        claim("data-fraud-score-1", ClaimPhase::Pending, None),
    ])
}
