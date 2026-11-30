//! The named-query table and the probe (Wave 16 phase 0).
//!
//! Provenance: the query strings are `derived` from `docs/plans/wave-16.md` (cAdvisor filter
//! `container!="",container!="POD"`, node joins need a `node` label never inferred from
//! `instance`, the rate window `max(5 m, step)`); every expected string is written by hand. The
//! metric and label names themselves (`container_cpu_usage_seconds_total`, `kube_pod_info`, ...)
//! are `pending`: no exporter documentation was read for this phase and no cluster was recorded.
//! The selector grammar is `derived` from <https://prometheus.io/docs/prometheus/latest/querying/basics/>
//! as quoted in the plan (regex matchers are fully anchored, at least one matcher must not match
//! the empty string).

use super::queries::{
    QueryRefusal, RequiredSeries, probe_promql, probe_verdict, promql, rate_window_seconds,
    required_series,
};
use lensai_core::{
    ContextId, Exporter, MetricQuery, MetricRange, MetricTarget, MetricsSourceStatus, ObjectRef,
    ResourceKind,
};
use std::collections::BTreeSet;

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
    // max(300, step): steps 15, 15, 90, 360, 3600 (lensai-core's ladder, worked there).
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
            query_scope: lensai_core::MetricScope::Node,
            target_scope: lensai_core::MetricScope::Pod,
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
    // and its exporter is the one lensai-core says.
    for query in MetricQuery::ALL {
        let required = required_series(query);
        assert_eq!(required.exporter, query.exporter(), "{query:?}");
        let target = match query.scope() {
            lensai_core::MetricScope::Pod => pod("web-0"),
            lensai_core::MetricScope::Node => MetricTarget::Node("node-a1".into()),
            lensai_core::MetricScope::Pvc => MetricTarget::Pvc(object(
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
            Exporter::Cadvisor | Exporter::KubeStateMetrics | Exporter::Kubelet => {
                assert!(required.labels.is_empty(), "{query:?}");
            }
        }
    }
}

#[test]
fn the_probe_counts_series_by_name_one_group_per_label_set() {
    let text = probe_promql(&[
        MetricQuery::PodCount,
        MetricQuery::CpuUsed,
        MetricQuery::Restarts,
        MetricQuery::MemAvailable,
        MetricQuery::Restarts,
    ]);
    assert_eq!(
        text,
        concat!(
            r#"count by (__name__) ({__name__=~"^(kube_pod_container_status_restarts_total|kube_pod_info)$"})"#,
            " or ",
            r#"count by (__name__) ({__name__=~"^(node_cpu_seconds_total|node_memory_MemAvailable_bytes)$",node!=""})"#
        )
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
