//! The mock's phase 2 states as scenario builders on [`PromScenario`] (Wave 17), one per state
//! family: exporters missing, node-exporter without a `node` label, many mountpoints, an old
//! `ReplicaSet`'s pods, gaps and a short retention on node, claim and workload series, and a pod
//! with no filesystem I/O. Fictional (rule E7).

use super::metrics::{FixtureSeries, PromScenario};
use super::metrics_demo_objects::{GIB, MIB};
use kubecortex_core::{MetricQuery, PodOwnerKind};

const MIN: u64 = 60;
const HOUR: u64 = 3600;

fn key(namespace: &str, name: &str) -> (String, String) {
    (namespace.to_owned(), name.to_owned())
}

/// The node-exporter queries.
const NODE_EXPORTER: [MetricQuery; 3] = [
    MetricQuery::CpuUsed,
    MetricQuery::MemAvailable,
    MetricQuery::FsFree,
];

impl PromScenario {
    fn missing_too(mut self, queries: &[MetricQuery]) -> Self {
        for q in queries {
            if !self.missing.contains(q) {
                self.missing.push(*q);
            }
        }
        self
    }

    /// n08: node-exporter is not scraped at all.
    #[must_use]
    pub fn without_node_exporter(self) -> Self {
        self.missing_too(&NODE_EXPORTER)
    }

    /// n09: node-exporter is scraped, but no series carries a `node` label (412, 412 and 1236
    /// series counted without it).
    #[must_use]
    pub fn without_node_label(mut self) -> Self {
        self.unlabelled = vec![
            (MetricQuery::CpuUsed, 1_236),
            (MetricQuery::MemAvailable, 4),
            (MetricQuery::FsFree, 44),
        ];
        self.missing_too(&NODE_EXPORTER)
    }

    /// w06 and s01: kube-state-metrics is not scraped (restarts, pod count, `kube_pod_owner`).
    #[must_use]
    pub fn without_kube_state_metrics(self) -> Self {
        self.missing_too(&[
            MetricQuery::Restarts,
            MetricQuery::PodCount,
            MetricQuery::PodOwners,
        ])
    }

    /// v05: kubelet volume stats are not scraped.
    #[must_use]
    pub fn without_volume_stats(self) -> Self {
        self.missing_too(&[
            MetricQuery::VolumeUsedBytes,
            MetricQuery::VolumeCapacityBytes,
        ])
    }

    /// p02: cAdvisor has no filesystem I/O series for `pod`.
    #[must_use]
    pub fn without_pod_fs(mut self, namespace: &str, pod: &str) -> Self {
        if let Some(all) = self.series.get_mut(&key(namespace, pod)) {
            all.retain(|s| !matches!(s.query, MetricQuery::PodFsRead | MetricQuery::PodFsWrite));
        }
        self
    }

    /// n07: `node` has eleven mountpoints; free bytes 10 GiB + k GiB for k in 0..11, so the
    /// three lowest (`/mnt/disk-00` to `/mnt/disk-02`) are the hidden ones.
    #[must_use]
    pub fn with_many_mountpoints(mut self, node: &str) -> Self {
        if let Some(all) = self.node_series.get_mut(node) {
            all.retain(|s| s.query != MetricQuery::FsFree);
            for k in 0..11_i64 {
                all.push(FixtureSeries::keyed(
                    MetricQuery::FsFree,
                    "mountpoint",
                    &format!("/mnt/disk-{k:02}"),
                    (10 + k) * GIB,
                    0,
                ));
            }
        }
        self
    }

    /// w05: nine pods of checkout-api's previous `ReplicaSet` (checkout-api-6c8d4b7f2) ran all day
    /// until it was scaled down 3 h ago, so 11 pods appear over 24 h. Their CPU is 100 + i m and
    /// memory 200 + i MiB (i = 0..8, in name order), no wobble.
    #[must_use]
    pub fn with_old_replica_set(mut self) -> Self {
        let names = [
            "4bq7x", "6tz2k", "8wd5m", "c3rn9", "f7hp1", "j2ks6", "m9xv4", "r5lg8", "w1cz3",
        ];
        for (i, suffix) in (0_i64..).zip(names) {
            let pod = format!("checkout-api-6c8d4b7f2-{suffix}");
            let ended = |mut s: FixtureSeries| {
                s.gaps_ago = vec![(3 * HOUR, 0)];
                s
            };
            self.series.insert(
                key("checkout", &pod),
                vec![
                    ended(FixtureSeries::level(
                        MetricQuery::CpuUsage,
                        "api",
                        100 + i,
                        0,
                    )),
                    ended(FixtureSeries::level(
                        MetricQuery::MemoryWorkingSet,
                        "api",
                        (200 + i) * MIB,
                        0,
                    )),
                    ended(FixtureSeries::level(MetricQuery::Restarts, "api", 0, 0)),
                ],
            );
            self.pod_owner.insert(
                key("checkout", &pod),
                (
                    PodOwnerKind::ReplicaSet,
                    "checkout-api-6c8d4b7f2".to_owned(),
                ),
            );
        }
        self
    }

    fn every_object_series(&mut self, edit: impl Fn(&mut FixtureSeries)) {
        self.node_series.values_mut().flatten().for_each(&edit);
        self.pvc_series.values_mut().flatten().for_each(&edit);
        let owned: Vec<(String, String)> = self.pod_owner.keys().cloned().collect();
        for pod in owned {
            if let Some(all) = self.series.get_mut(&pod) {
                all.iter_mut().for_each(&edit);
            }
        }
    }

    /// n04, w03, v03: every node, claim and workload pod series misses two runs (about 6 and 2
    /// minutes inside the last hour).
    #[must_use]
    pub fn with_object_gaps(mut self) -> Self {
        self.every_object_series(|s| {
            s.gaps_ago = vec![(43 * MIN, 37 * MIN), (16 * MIN, 14 * MIN)];
        });
        self
    }

    /// n05, w04, v04, p05: the source keeps 4 days 17 h 50 min, so at 7 d nothing older than
    /// that is there.
    #[must_use]
    pub fn with_short_retention(mut self) -> Self {
        let kept = 4 * 24 * HOUR + 17 * HOUR + 50 * MIN;
        let edit = |s: &mut FixtureSeries| {
            s.since_ago = Some(s.since_ago.map_or(kept, |since| since.min(kept)));
        };
        self.every_object_series(edit);
        self.series.values_mut().flatten().for_each(edit);
        self
    }
}
