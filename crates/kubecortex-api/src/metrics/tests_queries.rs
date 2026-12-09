//! The named-query table and the probe (Wave 16 phase 0).
//!
//! Provenance: the query strings are `derived` from `docs/plans/wave-16.md` (cAdvisor filter
//! `container!="",container!="POD"`, node joins need a `node` label never inferred from
//! `instance`, the rate window `max(5 m, step)`); every expected string is written by hand. The
//! metric and label names themselves (`container_cpu_usage_seconds_total`, `kube_pod_info`, ...)
//! are `pending`: no exporter documentation was read for this phase and no cluster was recorded.
//! The selector forms (`=~` regex matchers, `!=""`, `[300s]` durations, `count by`) are
//! `pending`: the `PromQL` basics page was not read for this phase.

use super::queries::{
    QueryRefusal, RequiredSeries, probe_promql, probe_unlabelled_promql, probe_verdict,
    probe_verdict_counted, promql, promql_by_pod, rate_window_seconds, required_series,
};
use kubecortex_core::{
    ContextId, Exporter, MetricQuery, MetricRange, MetricTarget, MetricsSourceStatus, ObjectRef,
    PodOwnerKind, ResourceKind, WorkloadOwners,
};
use std::collections::{BTreeMap, BTreeSet};

fn object(kind: ResourceKind, namespace: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.into(),
    }
}

fn pod(name: &str) -> MetricTarget {
    MetricTarget::Pod(object(ResourceKind::Pod, Some("shop"), name))
}

#[test]
fn the_rate_window_is_five_minutes_or_the_step() {
    // max(300, step): steps 15, 15, 90, 360, 3600 (kubecortex-core's ladder, worked there).
    let windows: Vec<u64> = MetricRange::ALL
        .into_iter()
        .map(rate_window_seconds)
        .collect();
    assert_eq!(windows, vec![300, 300, 300, 360, 3600]);
}

#[test]
fn pod_cpu_is_rated_per_container_without_the_pause_container() {
    assert_eq!(
        promql(MetricQuery::CpuUsage, &pod("web-0"), MetricRange::Hour1),
        Ok(concat!(
            "sum by (container) (rate(container_cpu_usage_seconds_total",
            r#"{namespace="shop",pod="web-0",container!="",container!="POD"}[300s]))"#
        )
        .to_owned())
    );
    assert_eq!(
        promql(
            MetricQuery::MemoryWorkingSet,
            &pod("web-0"),
            MetricRange::Day1
        ),
        Ok(concat!(
            "sum by (container) (container_memory_working_set_bytes",
            r#"{namespace="shop",pod="web-0",container!="",container!="POD"})"#
        )
        .to_owned())
    );
}

#[test]
fn the_window_follows_the_range() {
    // 7 d: step 3600, so the window is 3600 s.
    assert_eq!(
        promql(MetricQuery::FsWrite, &pod("web-0"), MetricRange::Days7),
        Ok(concat!(
            "sum by (container) (rate(container_fs_writes_bytes_total",
            r#"{namespace="shop",pod="web-0",container!="",container!="POD"}[3600s]))"#
        )
        .to_owned())
    );
}

#[test]
fn pod_network_is_per_interface_and_not_filtered_by_container() {
    // Network counters belong to the pod's sandbox, not to a container, so the container filter
    // would drop them; every container of a pod shares the interface, so `max` never adds copies.
    assert_eq!(
        promql(MetricQuery::NetRx, &pod("web-0"), MetricRange::Hour1),
        Ok(concat!(
            "max by (interface) (rate(container_network_receive_bytes_total",
            r#"{namespace="shop",pod="web-0"}[300s]))"#
        )
        .to_owned())
    );
}

#[test]
fn oom_kills_read_the_last_termination_reason() {
    assert_eq!(
        promql(MetricQuery::OomKills, &pod("web-0"), MetricRange::Hour1),
        Ok(concat!(
            "sum by (container) (kube_pod_container_status_last_terminated_reason",
            r#"{namespace="shop",pod="web-0",reason="OOMKilled"})"#
        )
        .to_owned())
    );
}

#[test]
fn node_queries_join_on_the_node_label() {
    let node = MetricTarget::Node("node-a1".into());
    assert_eq!(
        promql(MetricQuery::CpuUsed, &node, MetricRange::Hour1),
        Ok(r#"sum(rate(node_cpu_seconds_total{node="node-a1",mode!="idle"}[300s]))"#.to_owned())
    );
    assert_eq!(
        promql(MetricQuery::PodCount, &node, MetricRange::Hour1),
        Ok(r#"count(kube_pod_info{node="node-a1"})"#.to_owned())
    );
    for query in MetricQuery::ALL {
        if let Ok(text) = promql(query, &node, MetricRange::Hour1) {
            assert!(!text.contains("instance"), "{query:?}: {text}");
        }
    }
}

#[test]
fn volume_queries_name_the_claim() {
    let claim = MetricTarget::Pvc(object(
        ResourceKind::PersistentVolumeClaim,
        Some("shop"),
        "data-web-0",
    ));
    assert_eq!(
        promql(MetricQuery::VolumeUsedBytes, &claim, MetricRange::Hour1),
        Ok(
            r#"max(kubelet_volume_stats_used_bytes{namespace="shop",persistentvolumeclaim="data-web-0"})"#
                .to_owned()
        )
    );
}

#[test]
fn label_values_are_escaped_and_control_characters_refused() {
    // A backslash and a double quote each get a backslash.
    let odd = MetricTarget::Node(r#"a"b\c"#.into());
    assert_eq!(
        promql(MetricQuery::MemAvailable, &odd, MetricRange::Hour1),
        Ok(r#"max(node_memory_MemAvailable_bytes{node="a\"b\\c"})"#.to_owned())
    );
    let broken = MetricTarget::Node("a\nb".into());
    assert_eq!(
        promql(MetricQuery::MemAvailable, &broken, MetricRange::Hour1),
        Err(QueryRefusal::UnsafeLabelValue)
    );
}

#[test]
fn a_query_of_another_scope_is_refused() {
    assert_eq!(
        promql(MetricQuery::CpuUsed, &pod("web-0"), MetricRange::Hour1),
        Err(QueryRefusal::ScopeMismatch {
            query: "node_cpu_used",
            query_scope: kubecortex_core::MetricScope::Node,
            target_scope: kubecortex_core::MetricScope::Pod,
        })
    );
}

#[test]
fn workloads_wait_for_owner_resolution() {
    // Never summed by a name match: until IR-3 resolves pods through owners, it is refused.
    let workload = MetricTarget::Workload(object(ResourceKind::Deployment, Some("shop"), "web"));
    assert_eq!(
        promql(MetricQuery::CpuUsage, &workload, MetricRange::Hour1),
        Err(QueryRefusal::WorkloadNotYet)
    );
}

#[test]
fn a_pod_target_must_be_a_namespaced_pod() {
    let no_namespace = MetricTarget::Pod(object(ResourceKind::Pod, None, "web-0"));
    assert_eq!(
        promql(MetricQuery::CpuUsage, &no_namespace, MetricRange::Hour1),
        Err(QueryRefusal::NoNamespace)
    );
    let wrong_kind = MetricTarget::Pod(object(ResourceKind::Service, Some("shop"), "web"));
    assert_eq!(
        promql(MetricQuery::CpuUsage, &wrong_kind, MetricRange::Hour1),
        Err(QueryRefusal::WrongKind {
            found: "Service",
            expected: "Pod",
        })
    );
}

#[test]
fn every_query_reads_exactly_its_required_metric() {
    // The table and the query strings cannot drift apart: each query's text names its metric,
    // and its exporter is the one kubecortex-core says.
    for query in MetricQuery::ALL {
        let required = required_series(query);
        assert_eq!(required.exporter, query.exporter(), "{query:?}");
        // The Traffic queries (Wave 38) are read for workloads only.
        let workload_only = matches!(
            query,
            MetricQuery::TrafficRequests
                | MetricQuery::TrafficErrors
                | MetricQuery::LatencyP50
                | MetricQuery::LatencyP95
                | MetricQuery::CpuThrottled
        );
        let target = match query.scope() {
            kubecortex_core::MetricScope::Pod if workload_only => {
                MetricTarget::WorkloadTotal(checkout_owners(&["checkout-api-7d9f8c6b5"]))
            }
            kubecortex_core::MetricScope::Pod => pod("web-0"),
            kubecortex_core::MetricScope::Node => MetricTarget::Node("node-a1".into()),
            kubecortex_core::MetricScope::Pvc => MetricTarget::Pvc(object(
                ResourceKind::PersistentVolumeClaim,
                Some("shop"),
                "data-web-0",
            )),
        };
        let text = promql(query, &target, MetricRange::Hour1).unwrap();
        assert!(text.contains(required.metric), "{query:?}: {text}");
        for label in required.labels {
            assert!(text.contains(&format!("{label}=")), "{query:?}: {text}");
        }
    }
}

#[test]
fn metric_names_need_no_escaping() {
    // [a-zA-Z_:][a-zA-Z0-9_:]*: no regex metacharacter and no quote, so the probe's regex is safe.
    for query in MetricQuery::ALL {
        let name = required_series(query).metric;
        let mut chars = name.chars();
        let first = chars.next().unwrap();
        assert!(first.is_ascii_alphabetic() || first == '_' || first == ':');
        assert!(
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':'),
            "{name}"
        );
    }
}

#[test]
fn node_exporter_series_must_carry_a_node_label() {
    for query in MetricQuery::ALL {
        let required = required_series(query);
        match required.exporter {
            Exporter::NodeExporter => assert_eq!(required.labels, ["node"]),
            Exporter::Cadvisor
            | Exporter::KubeStateMetrics
            | Exporter::Kubelet
            | Exporter::IstioProxy => {
                assert!(required.labels.is_empty(), "{query:?}");
            }
        }
    }
}

#[test]
fn the_probe_counts_series_by_name_one_group_per_label_set() {
    assert_eq!(probe_promql(&[]), None);
    let text = probe_promql(&[
        MetricQuery::PodCount,
        MetricQuery::CpuUsed,
        MetricQuery::Restarts,
        MetricQuery::MemAvailable,
        MetricQuery::Restarts,
    ]);
    assert_eq!(
        text.as_deref(),
        Some(concat!(
            r#"count by (__name__) ({__name__=~"^(kube_pod_container_status_restarts_total|kube_pod_info)$"})"#,
            // `on (__name__)`: a plain `or` leaves the metric name out when it compares label sets
            // (Prometheus v2.54.1, promql/engine.go, `signatureFunc`), so it would drop every
            // node-exporter count once the first part has one.
            " or on (__name__) ",
            r#"count by (__name__) ({__name__=~"^(node_cpu_seconds_total|node_memory_MemAvailable_bytes)$",node!=""})"#,
            " or on (__name__) ",
            r#"count by (__name__) ({__name__=~"^(node_cpu_seconds_total|node_memory_MemAvailable_bytes)$",pod!=""}"#,
            r#" and on (namespace, pod) kube_pod_info{node!=""})"#
        ))
    );
}

// provenance: derived. kube-prometheus-stack scrapes node-exporter with `namespace`, `pod` and
// `instance` but no `node` label; kube-state-metrics' `kube_pod_info` names the node of every pod
// (kube-state-metrics docs/metrics/workload/pod-metrics.md). `and on (namespace, pod)` keeps the
// left side's series and values, so nothing is inferred from `instance`.
#[test]
fn node_exporter_series_without_a_node_label_are_found_by_their_pod() {
    let node = MetricTarget::Node("node-a1".into());
    let text = |query| promql_by_pod(query, &node, MetricRange::Hour1);
    assert_eq!(
        text(MetricQuery::CpuUsed).as_deref(),
        Some(concat!(
            r#"max(sum by (namespace, pod) (rate(node_cpu_seconds_total{pod!="",mode!="idle"}[300s])"#,
            r#" and on (namespace, pod) kube_pod_info{node="node-a1"}))"#
        ))
    );
    assert_eq!(
        text(MetricQuery::MemAvailable).as_deref(),
        Some(concat!(
            r#"max(node_memory_MemAvailable_bytes{pod!=""}"#,
            r#" and on (namespace, pod) kube_pod_info{node="node-a1"})"#
        ))
    );
    assert_eq!(
        text(MetricQuery::FsFree).as_deref(),
        Some(concat!(
            r#"max by (device, mountpoint) (node_filesystem_avail_bytes{pod!="",fstype!~"tmpfs|overlay|squashfs"}"#,
            r#" and on (namespace, pod) kube_pod_info{node="node-a1"})"#
        ))
    );
    // kube_pod_info carries the node itself, and a pod's series need no node.
    assert_eq!(text(MetricQuery::PodCount), None);
    assert_eq!(
        promql_by_pod(MetricQuery::CpuUsage, &pod("web-0"), MetricRange::Hour1),
        None
    );
}

#[test]
fn a_missing_metric_names_its_exporter() {
    let queries = [
        MetricQuery::CpuUsage,
        MetricQuery::Restarts,
        MetricQuery::CpuUsed,
    ];
    let present: BTreeSet<String> = ["container_cpu_usage_seconds_total".to_owned()].into();
    let verdict = probe_verdict(&queries, &present);
    assert_eq!(
        verdict.missing,
        vec![
            RequiredSeries {
                metric: "kube_pod_container_status_restarts_total",
                labels: &[],
                exporter: Exporter::KubeStateMetrics,
            },
            RequiredSeries {
                metric: "node_cpu_seconds_total",
                labels: &["node"],
                exporter: Exporter::NodeExporter,
            },
        ]
    );
    assert_eq!(verdict.refusal(MetricQuery::CpuUsage), None);
    assert_eq!(
        verdict.refusal(MetricQuery::Restarts).as_deref(),
        Some(
            "kube-state-metrics not scraped: kube_pod_container_status_restarts_total has no series"
        )
    );
    assert_eq!(
        verdict.refusal(MetricQuery::CpuUsed).as_deref(),
        Some("node-exporter not scraped: node_cpu_seconds_total has no series with a `node` label")
    );
    assert_eq!(
        verdict.status(),
        Some(MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::KubeStateMetrics, Exporter::NodeExporter],
        })
    );
}

#[test]
fn nothing_missing_is_no_status_change() {
    let queries = [MetricQuery::PodCount];
    let present: BTreeSet<String> = ["kube_pod_info".to_owned()].into();
    let verdict = probe_verdict(&queries, &present);
    assert_eq!(verdict.missing, Vec::new());
    assert_eq!(verdict.status(), None);
}

fn checkout_owners(owners: &[&str]) -> WorkloadOwners {
    WorkloadOwners {
        workload: object(ResourceKind::Deployment, Some("shop"), "checkout-api"),
        owner_kind: PodOwnerKind::ReplicaSet,
        owners: owners.iter().map(|o| (*o).to_owned()).collect(),
    }
}

#[test]
fn every_query_reads_its_metric_for_workload_targets_or_is_refused_by_name() {
    // Wave 17 (decision 21): only CPU, memory, restarts and pod owners have a workload form;
    // Wave 38 adds the five Traffic queries.
    let owners = checkout_owners(&["checkout-api-7d9f8c6b5"]);
    for query in MetricQuery::ALL {
        for target in [
            MetricTarget::WorkloadPods(owners.clone()),
            MetricTarget::WorkloadTotal(owners.clone()),
        ] {
            let result = promql(query, &target, MetricRange::Hour1);
            match query {
                MetricQuery::CpuUsage
                | MetricQuery::MemoryWorkingSet
                | MetricQuery::Restarts
                | MetricQuery::PodOwners
                | MetricQuery::TrafficRequests
                | MetricQuery::TrafficErrors
                | MetricQuery::LatencyP50
                | MetricQuery::LatencyP95
                | MetricQuery::CpuThrottled => {
                    let text = result.unwrap();
                    assert!(text.contains(required_series(query).metric), "{text}");
                    assert!(text.contains("kube_pod_owner{"), "{text}");
                }
                MetricQuery::OomKills
                | MetricQuery::LastTerminatedReason
                | MetricQuery::NetRx
                | MetricQuery::NetTx
                | MetricQuery::FsRead
                | MetricQuery::FsWrite
                | MetricQuery::PodFsRead
                | MetricQuery::PodFsWrite => assert_eq!(
                    result,
                    Err(QueryRefusal::NotForWorkloads {
                        query: query.wire()
                    })
                ),
                MetricQuery::CpuUsed
                | MetricQuery::MemAvailable
                | MetricQuery::FsFree
                | MetricQuery::PodCount
                | MetricQuery::VolumeUsedBytes
                | MetricQuery::VolumeCapacityBytes => {
                    assert!(matches!(result, Err(QueryRefusal::ScopeMismatch { .. })));
                }
            }
        }
    }
}

#[test]
fn workload_queries_join_on_kube_pod_owner_never_on_pod_names() {
    // Derived by hand from decision 21: the cAdvisor series of the namespace, times the
    // owner gauge matched on (namespace, pod), summed per pod; the total drops `by (pod)`.
    // Two owners (the current and an older ReplicaSet), sorted as given, `-` needs no
    // quote_meta escape.
    let owners = checkout_owners(&["checkout-api-6c8d4b7f2", "checkout-api-7d9f8c6b5"]);
    let sel = r#"kube_pod_owner{namespace="shop",owner_kind="ReplicaSet",owner_name=~"^(checkout-api-6c8d4b7f2|checkout-api-7d9f8c6b5)$"}"#;
    assert_eq!(
        promql(
            MetricQuery::CpuUsage,
            &MetricTarget::WorkloadPods(owners.clone()),
            MetricRange::Hour1
        ),
        Ok(format!(
            r#"sum by (pod) (rate(container_cpu_usage_seconds_total{{namespace="shop",container!="",container!="POD"}}[300s]) * on (namespace, pod) group_left () max by (namespace, pod) ({sel}))"#
        ))
    );
    assert_eq!(
        promql(
            MetricQuery::MemoryWorkingSet,
            &MetricTarget::WorkloadTotal(owners.clone()),
            MetricRange::Hour1
        ),
        Ok(format!(
            r#"sum (container_memory_working_set_bytes{{namespace="shop",container!="",container!="POD"}} * on (namespace, pod) group_left () max by (namespace, pod) ({sel}))"#
        ))
    );
    assert_eq!(
        promql(
            MetricQuery::PodOwners,
            &MetricTarget::WorkloadTotal(owners),
            MetricRange::Hour1
        ),
        Ok(format!("count (max by (namespace, pod) ({sel}))"))
    );
}

#[test]
fn workload_owner_names_are_regex_quoted_and_an_empty_set_is_refused() {
    // A `.` in a name would match any character; quote_meta makes it `\.`, and the string
    // escape doubles the backslash: `a\\.b` in the PromQL text.
    let mut owners = checkout_owners(&["a.b"]);
    owners.owner_kind = PodOwnerKind::StatefulSet;
    let text = promql(
        MetricQuery::Restarts,
        &MetricTarget::WorkloadTotal(owners.clone()),
        MetricRange::Hour1,
    )
    .unwrap();
    assert!(
        text.contains(r#"owner_kind="StatefulSet",owner_name=~"^(a\\.b)$""#),
        "{text}"
    );
    owners.owners.clear();
    assert_eq!(
        promql(
            MetricQuery::Restarts,
            &MetricTarget::WorkloadPods(owners),
            MetricRange::Hour1
        ),
        Err(QueryRefusal::NoOwners)
    );
}

#[test]
fn pod_filesystem_io_is_the_pod_total_and_owners_name_the_owner() {
    assert_eq!(
        promql(MetricQuery::PodFsRead, &pod("web-0"), MetricRange::Hour1),
        Ok(r#"sum(rate(container_fs_reads_bytes_total{namespace="shop",pod="web-0",container!="",container!="POD"}[300s]))"#.to_owned())
    );
    assert_eq!(
        promql(MetricQuery::PodFsWrite, &pod("web-0"), MetricRange::Days7),
        Ok(r#"sum(rate(container_fs_writes_bytes_total{namespace="shop",pod="web-0",container!="",container!="POD"}[3600s]))"#.to_owned())
    );
    assert_eq!(
        promql(MetricQuery::PodOwners, &pod("web-0"), MetricRange::Hour1),
        Ok(
            r#"max by (owner_kind, owner_name) (kube_pod_owner{namespace="shop",pod="web-0"})"#
                .to_owned()
        )
    );
}

#[test]
fn the_second_probe_counts_labelled_metrics_without_their_labels() {
    // Only node-exporter metrics need a label; a pod-only set needs no second probe.
    assert_eq!(probe_unlabelled_promql(&[MetricQuery::CpuUsage]), None);
    assert_eq!(
        probe_unlabelled_promql(&[
            MetricQuery::FsFree,
            MetricQuery::CpuUsed,
            MetricQuery::PodCount
        ])
        .as_deref(),
        Some(
            r#"count by (__name__) ({__name__=~"^(node_cpu_seconds_total|node_filesystem_avail_bytes)$"})"#
        )
    );
}

#[test]
fn node_exporter_without_a_node_label_is_told_apart_from_not_scraped() {
    let queries = [
        MetricQuery::CpuUsed,
        MetricQuery::MemAvailable,
        MetricQuery::Restarts,
    ];
    let present = BTreeSet::new();
    // n09: 4 series of node_cpu_seconds_total, none with `node`; MemAvailable has none at all.
    let counts: BTreeMap<String, u64> = [("node_cpu_seconds_total".to_owned(), 4)].into();
    let verdict = probe_verdict_counted(&queries, &present, &counts);
    assert_eq!(
        verdict.refusal(MetricQuery::CpuUsed).as_deref(),
        Some(
            "No node label on node-exporter series: node_cpu_seconds_total has 4 series and \
             none carries a node label. KubeCortex AI does not work out the node from instance."
        )
    );
    // n08: counted and absent, the mock's words.
    assert_eq!(
        verdict.refusal(MetricQuery::MemAvailable).as_deref(),
        Some("node-exporter not scraped: node_memory_MemAvailable_bytes has no series.")
    );
    // A series that needs no label keeps the phase 1 words, whatever the second probe found.
    assert_eq!(
        verdict.refusal(MetricQuery::Restarts).as_deref(),
        Some(
            "kube-state-metrics not scraped: kube_pod_container_status_restarts_total has no series"
        )
    );
    assert_eq!(
        verdict.status(),
        Some(MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::KubeStateMetrics, Exporter::NodeExporter],
        })
    );
}

#[test]
fn traffic_queries_are_the_derived_ratios_and_quantiles_over_the_owner_join() {
    // provenance: observed, read 2026-12-10, for the metric and label names, derived for the
    // PromQL built from them.
    // - https://istio.io/latest/docs/reference/config/metrics/ : `istio_requests_total` is a
    //   COUNTER "incremented for every request handled by an Istio proxy"; the label
    //   `response_code` is the response code of the request and is present on HTTP metrics;
    //   `reporter` is `destination` when the report comes from a server Istio proxy;
    //   `istio_request_duration_milliseconds` is a DISTRIBUTION (the Envoy histogram). That page
    //   does not spell out the `_bucket` series or the `le` label: they are the Prometheus
    //   histogram exposition convention, so `_bucket` and `le` stay `pending` until a recording.
    // - https://github.com/google/cadvisor/blob/master/docs/storage/prometheus.md :
    //   `container_cpu_cfs_periods_total` is a counter, "Number of elapsed enforcement period
    //   intervals"; `container_cpu_cfs_throttled_periods_total` is a counter, "Number of throttled
    //   period intervals".
    // Derivations, window 300 s, `join` = the owner join of decision 21:
    // - requests per second = sum(rate(istio_requests_total{reporter="destination"}[300s])),
    //   a per-second rate of a counter, over the workload's pods;
    // - 5xx share = rate of the series with response_code matching 5xx divided by the rate of
    //   all, so a pod with no requests (denominator 0, filtered by `> 0`) has no share, and a pod
    //   with requests but no 5xx series reads 0 through `or 0 * all`;
    // - p50, p95 = histogram_quantile(q, sum by (le) (rate(..._bucket[300s]))), the standard
    //   quantile of a Prometheus histogram's bucket rates;
    // - throttling share = rate(throttled periods) / rate(elapsed periods): the fraction of
    //   enforcement periods in which the container was throttled, both counters from the cAdvisor
    //   definitions above, filtered `> 0` for a container with no periods.
    let owners = checkout_owners(&["checkout-api-7d9f8c6b5"]);
    let join = r#"* on (namespace, pod) group_left () max by (namespace, pod) (kube_pod_owner{namespace="shop",owner_kind="ReplicaSet",owner_name=~"^(checkout-api-7d9f8c6b5)$"})"#;
    let mesh = r#"{reporter="destination",namespace="shop"}"#;
    let total = MetricTarget::WorkloadTotal(owners.clone());
    let all = format!("sum (rate(istio_requests_total{mesh}[300s]) {join})");
    assert_eq!(
        promql(MetricQuery::TrafficRequests, &total, MetricRange::Hour1),
        Ok(all.clone())
    );
    let bad = format!(
        r#"sum (rate(istio_requests_total{{reporter="destination",namespace="shop",response_code=~"5.."}}[300s]) {join})"#
    );
    assert_eq!(
        promql(MetricQuery::TrafficErrors, &total, MetricRange::Hour1),
        Ok(format!("({bad} or 0 * {all}) / ({all} > 0)"))
    );
    assert_eq!(
        promql(MetricQuery::LatencyP95, &total, MetricRange::Hour1),
        Ok(format!(
            "histogram_quantile(0.95, sum by (le) (rate(istio_request_duration_milliseconds_bucket{mesh}[300s]) {join}))"
        ))
    );
    // Per pod: grouped by pod (and le for a quantile).
    let pods = MetricTarget::WorkloadPods(owners);
    assert_eq!(
        promql(MetricQuery::LatencyP50, &pods, MetricRange::Hour1),
        Ok(format!(
            "histogram_quantile(0.5, sum by (pod, le) (rate(istio_request_duration_milliseconds_bucket{mesh}[300s]) {join}))"
        ))
    );
    let c = r#",container!="",container!="POD""#;
    let throttled = format!(
        r#"sum by (pod) (rate(container_cpu_cfs_throttled_periods_total{{namespace="shop"{c}}}[300s]) {join})"#
    );
    let periods = format!(
        r#"sum by (pod) (rate(container_cpu_cfs_periods_total{{namespace="shop"{c}}}[300s]) {join})"#
    );
    assert_eq!(
        promql(MetricQuery::CpuThrottled, &pods, MetricRange::Hour1),
        Ok(format!("{throttled} / ({periods} > 0)"))
    );
}

#[test]
fn traffic_queries_are_for_workloads_only() {
    let pod = MetricTarget::Pod(object(ResourceKind::Pod, Some("shop"), "checkout-api-1"));
    for query in [
        MetricQuery::TrafficRequests,
        MetricQuery::TrafficErrors,
        MetricQuery::LatencyP50,
        MetricQuery::LatencyP95,
        MetricQuery::CpuThrottled,
    ] {
        assert_eq!(
            promql(query, &pod, MetricRange::Hour1),
            Err(QueryRefusal::WorkloadsOnly {
                query: query.wire()
            })
        );
    }
}
