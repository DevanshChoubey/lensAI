//! The mock's Traffic section data (Wave 38, `gred` in `design/mock/index.html`): `checkout-api`
//! with three pods, one of them (`k7c2n`) slow and throttled. Fictional (rule E7). Opt in with
//! [`PromScenario::with_traffic`]; the default demo has no mesh series.

use super::metrics::{FixtureSeries, PromScenario};
use kubecortex_core::{MetricQuery, PodOwnerKind, PodPhase, WorkloadPod};

/// The third checkout pod the Traffic state adds.
const ODD_POD: &str = "checkout-api-7d9f8c6b5-k7c2n";

fn s(query: MetricQuery, value: i64) -> FixtureSeries {
    FixtureSeries::keyed(query, "", "", value, 0)
}

fn pod_series(rps: i64, errors: i64, p95: i64, throttled: i64) -> Vec<FixtureSeries> {
    vec![
        s(MetricQuery::TrafficRequests, rps),
        s(MetricQuery::TrafficErrors, errors),
        s(MetricQuery::LatencyP95, p95),
        s(MetricQuery::CpuThrottled, throttled),
    ]
}

impl PromScenario {
    /// The Traffic data: `checkout-api` has three pods (the mock's `k7c2n` joins the two the demo
    /// has). Requests per second in thousandths, shares in parts per million, latency in
    /// milliseconds:
    ///
    /// - `2xkqp`: 61/s, 0.3%, p95 120 ms, 2% throttled.
    /// - `9wq4m`: 60/s, 0.2%, p95 118 ms, 3% throttled.
    /// - `k7c2n`: 61/s, 0.8%, p95 1.9 s, 31% throttled.
    /// - the workload: 182/s, 0.4%, p50 38 ms, p95 640 ms, 11% throttled.
    #[must_use]
    pub fn with_traffic(mut self) -> Self {
        let checkout = "checkout".to_owned();
        let owner = "checkout-api-7d9f8c6b5".to_owned();
        let pods = [
            (
                "checkout-api-7d9f8c6b5-2xkqp",
                pod_series(61_000, 3_000, 120, 20_000),
            ),
            (
                "checkout-api-7d9f8c6b5-9wq4m",
                pod_series(60_000, 2_000, 118, 30_000),
            ),
            (ODD_POD, pod_series(61_000, 8_000, 1_900, 310_000)),
        ];
        for (pod, traffic) in pods {
            self.series
                .entry((checkout.clone(), pod.to_owned()))
                .or_default()
                .extend(traffic);
        }
        self.pod_owner.insert(
            (checkout.clone(), ODD_POD.to_owned()),
            (PodOwnerKind::ReplicaSet, owner.clone()),
        );
        if let Some(found) = self
            .workloads
            .get_mut(&(checkout.clone(), "checkout-api".to_owned()))
        {
            found.pods.push(WorkloadPod {
                name: ODD_POD.to_owned(),
                phase: PodPhase::Running,
                node: None,
            });
        }
        // metrics-server has a sample for it, like its two siblings (205 m, 322 MiB).
        self.usage.insert(
            ("checkout".to_owned(), ODD_POD.to_owned()),
            (210, 320 * 1024 * 1024),
        );
        self.traffic_totals.insert(
            (checkout, owner),
            vec![
                s(MetricQuery::TrafficRequests, 182_000),
                s(MetricQuery::TrafficErrors, 4_000),
                s(MetricQuery::LatencyP50, 38),
                s(MetricQuery::LatencyP95, 640),
                s(MetricQuery::CpuThrottled, 110_000),
            ],
        );
        self
    }

    /// The mock's "no request series": no mesh, so the four request figures have no series, and
    /// throttling (cAdvisor) is still read.
    #[must_use]
    pub fn without_mesh(mut self) -> Self {
        self.missing.extend([
            MetricQuery::TrafficRequests,
            MetricQuery::TrafficErrors,
            MetricQuery::LatencyP50,
            MetricQuery::LatencyP95,
        ]);
        self
    }

    /// The mock's "1 pod no series": `pod`'s proxy is not scraped, so it has no Traffic series.
    #[must_use]
    pub fn without_pod_traffic(mut self, namespace: &str, pod: &str) -> Self {
        if let Some(all) = self.series.get_mut(&(namespace.to_owned(), pod.to_owned())) {
            all.retain(|s| {
                !matches!(
                    s.query,
                    MetricQuery::TrafficRequests
                        | MetricQuery::TrafficErrors
                        | MetricQuery::LatencyP95
                        | MetricQuery::CpuThrottled
                )
            });
        }
        self
    }
}
