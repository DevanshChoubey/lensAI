//! The mock's Prometheus on `staging-eu` (Wave 16 phase 1): `monitoring/kube-prom-prometheus`
//! port 9090, the pods' history and their metrics-server "now". Fictional (rule E7).

use super::metrics::{FixtureSeries, PromAnswer, PromScenario};
use super::metrics_demo_objects::{
    claims, extra_pod_series, extra_usage, node_series, pod_io, pod_owner, pvc_series, workloads,
};
use kubecortex_core::{
    ForwardedPod, MetricQuery, PortForwardAccess, PrometheusCandidate, PrometheusFlavour,
};
use std::collections::BTreeMap;

const MIB: i64 = 1024 * 1024;
const MIN: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// The mock's Prometheus Service.
pub fn kube_prom() -> PrometheusCandidate {
    PrometheusCandidate {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
    }
}

/// The mock's three candidates ("several, pick one").
pub fn several() -> Vec<PrometheusCandidate> {
    vec![
        kube_prom(),
        PrometheusCandidate {
            namespace: "monitoring".to_owned(),
            service: "prometheus-operated".to_owned(),
            port: 9090,
            flavour: PrometheusFlavour::Prometheus,
        },
        PrometheusCandidate {
            namespace: "observability".to_owned(),
            service: "vmsingle-metrics".to_owned(),
            port: 8429,
            flavour: PrometheusFlavour::VictoriaMetrics,
        },
    ]
}

fn cpu(container: &str, base: i64, swing: i64, since: Option<u64>) -> FixtureSeries {
    FixtureSeries {
        since_ago: since,
        ..FixtureSeries::level(MetricQuery::CpuUsage, container, base, swing)
    }
}

fn mem(container: &str, mib: i64, swing_mib: i64, since: Option<u64>) -> FixtureSeries {
    FixtureSeries {
        since_ago: since,
        ..FixtureSeries::level(
            MetricQuery::MemoryWorkingSet,
            container,
            mib * MIB,
            swing_mib * MIB,
        )
    }
}

fn restarts(container: &str, bumps: &[u64], since: Option<u64>) -> FixtureSeries {
    FixtureSeries {
        since_ago: since,
        bumps_ago: bumps.to_vec(),
        ..FixtureSeries::level(
            MetricQuery::Restarts,
            container,
            i64::try_from(bumps.len()).unwrap_or(0),
            0,
        )
    }
}

fn key(namespace: &str, pod: &str) -> (String, String) {
    (namespace.to_owned(), pod.to_owned())
}

/// The pods' metrics-server "now": (CPU millicores, working-set bytes).
fn demo_usage() -> BTreeMap<(String, String), (u64, u64)> {
    BTreeMap::from([
        (
            key("checkout", "checkout-api-7d9f8c6b5-2xkqp"),
            (205, 322 * 1_048_576),
        ),
        (
            key("checkout", "checkout-api-7d9f8c6b5-9wq4m"),
            (198, 318 * 1_048_576),
        ),
        (
            key("checkout", "cart-worker-5c8b7f9d4-hh2lz"),
            (64, 152 * 1_048_576),
        ),
        (
            key("ingress", "edge-proxy-6c9d8f7b4-4m2wx"),
            (51, 97 * 1_048_576),
        ),
        (
            key("payments", "payments-gateway-66b4d7c8f-lm5sd"),
            (120, 240 * 1_048_576),
        ),
        (
            key("payments", "payments-gateway-66b4d7c8f-x2v9p"),
            (110, 231 * 1_048_576),
        ),
    ])
}

/// The pod the mock's port-forward goes to.
pub const FORWARDED_POD: &str = "prometheus-kube-prom-prometheus-0";

/// The pods' history: phase 1's containers plus phase 2's network and filesystem I/O.
fn demo_series() -> BTreeMap<(String, String), Vec<FixtureSeries>> {
    let checkout_age = Some(3 * HOUR + 12 * MIN);
    let gateway_age = Some(52 * MIN);
    let cart_age = Some(6 * DAY);
    let checkout = |pod: &str| {
        (
            key("checkout", pod),
            vec![
                cpu("api", 180, 30, checkout_age),
                cpu("mesh-proxy", 22, 6, checkout_age),
                mem("api", 270, 30, checkout_age),
                mem("mesh-proxy", 41, 2, checkout_age),
                restarts("api", &[], checkout_age),
                restarts("mesh-proxy", &[], checkout_age),
            ]
            .into_iter()
            .chain(pod_io(
                96 * 1024,
                64 * 1024,
                2 * 1024,
                8 * 1024,
                checkout_age,
            ))
            .collect(),
        )
    };
    let gateway = |pod: &str, count: u64| {
        let bumps: Vec<u64> = (0..count).map(|k| 2 * MIN + k * 170).collect();
        (
            key("payments", pod),
            vec![
                cpu("gateway", 80, 50, gateway_age),
                mem("gateway", 150, 90, gateway_age),
                restarts("gateway", &bumps, gateway_age),
            ]
            .into_iter()
            // 419 KiB/s rx, 275 KiB/s tx, 11 KiB/s read, 50 KiB/s write (p01).
            .chain(pod_io(
                419 * 1024,
                275 * 1024,
                11 * 1024,
                50 * 1024,
                gateway_age,
            ))
            .collect(),
        )
    };
    let mut series = BTreeMap::from([
        checkout("checkout-api-7d9f8c6b5-2xkqp"),
        checkout("checkout-api-7d9f8c6b5-9wq4m"),
        gateway("payments-gateway-66b4d7c8f-lm5sd", 17),
        gateway("payments-gateway-66b4d7c8f-x2v9p", 16),
        (
            key("checkout", "cart-worker-5c8b7f9d4-hh2lz"),
            vec![
                cpu("worker", 60, 15, cart_age),
                mem("worker", 150, 10, cart_age),
                restarts("worker", &[], cart_age),
            ],
        ),
        (
            key("ingress", "edge-proxy-6c9d8f7b4-4m2wx"),
            vec![
                cpu("proxy", 40, 20, None),
                mem("proxy", 96, 8, None),
                restarts("proxy", &[], None),
            ],
        ),
    ]);
    series.extend(extra_pod_series());
    series
}

impl PromScenario {
    /// The mock's reachable Prometheus on `staging-eu`, with the pods' history.
    pub fn demo() -> Self {
        let series = demo_series();
        let mut usage = demo_usage();
        usage.extend(extra_usage());
        Self {
            candidates: Ok(vec![kube_prom()]),
            proxy: PromAnswer::Reachable {
                version: Some("2.53.1".to_owned()),
            },
            forward: PromAnswer::Reachable {
                version: Some("2.53.1".to_owned()),
            },
            port_forward: PortForwardAccess::Allowed,
            forwarded: ForwardedPod {
                pod: FORWARDED_POD.to_owned(),
                replaced: None,
            },
            missing: Vec::new(),
            series,
            usage,
            unlabelled: Vec::new(),
            node_series: node_series(),
            pvc_series: pvc_series(),
            traffic_totals: BTreeMap::new(),
            pod_owner: pod_owner(),
            workloads: workloads(),
            claims: claims(),
        }
    }

    /// The mock's "Gaps in the data": `pod`'s samples are missing over two runs (about 6 and 2
    /// minutes inside the last hour).
    #[must_use]
    pub fn with_gaps(mut self, namespace: &str, pod: &str) -> Self {
        if let Some(all) = self.series.get_mut(&key(namespace, pod)) {
            for s in all {
                s.gaps_ago = vec![(43 * MIN, 37 * MIN), (16 * MIN, 14 * MIN)];
            }
        }
        self
    }

    /// The mock's capped state: eight debug containers join `pod`, so ten series per chart.
    #[must_use]
    pub fn with_debug_containers(mut self, namespace: &str, pod: &str) -> Self {
        let names = [
            "debug-4kq2x",
            "debug-7mtw9",
            "debug-b2rz6",
            "debug-c8hn1",
            "debug-f5vd3",
            "debug-k9pl7",
            "debug-q3xs8",
            "debug-w6jy2",
        ];
        if let Some(all) = self.series.get_mut(&key(namespace, pod)) {
            for (i, name) in (0_i64..).zip(names) {
                all.push(cpu(name, 3 + i, 0, None));
                all.push(mem(name, 9 + i, 0, None));
                all.push(restarts(name, &[], None));
            }
        }
        self
    }
}
