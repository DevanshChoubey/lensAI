//! Metrics types (Wave 16). Provenance: `derived` from `docs/plans/wave-16.md` (owner decisions
//! 2026-12-01) and the range limits in `lensai-registry/src/extensions/providers.rs:37-45`
//! (range 5 min to 7 d, step at least 15 s, at most 250 points, at most 8 series). Every number is
//! worked by hand below.

use super::*;
use std::collections::BTreeSet;

#[test]
fn steps_are_worked_by_hand() {
    // step = max(15, ceil(range / 250)):
    // 15 m = 900 s, 900 / 250 = 3.6 -> 4, max with 15 -> 15.
    // 1 h = 3600 s, 14.4 -> 15 -> 15.
    // 6 h = 21600 s, 86.4 -> 87.
    // 24 h = 86400 s, 345.6 -> 346.
    // 7 d = 604800 s, 2419.2 -> 2420.
    let steps: Vec<(u64, u64)> = MetricRange::ALL
        .into_iter()
        .map(|r| (r.seconds(), r.step_seconds()))
        .collect();
    assert_eq!(
        steps,
        vec![
            (900, 15),
            (3600, 15),
            (21_600, 87),
            (86_400, 346),
            (604_800, 2420)
        ]
    );
}

#[test]
fn no_range_has_more_than_250_points() {
    // Points from start to end inclusive: floor(range / step) + 1.
    // 900/15 = 60 -> 61; 3600/15 = 240 -> 241; 21600/87 = 248.27 -> 249;
    // 86400/346 = 249.7 -> 250; 604800/2420 = 249.9 -> 250. A step rounded down (86) would give
    // 21600/86 = 251.2 -> 252 points for 6 h, over the limit.
    let points: Vec<u64> = MetricRange::ALL
        .into_iter()
        .map(|r| r.seconds() / r.step_seconds() + 1)
        .collect();
    assert_eq!(points, vec![61, 241, 249, 250, 250]);
}

#[test]
fn every_range_is_inside_the_provider_limits() {
    for range in MetricRange::ALL {
        assert!((300..=604_800).contains(&range.seconds()), "{range:?}");
        assert!(range.step_seconds() >= 15, "{range:?}");
    }
}

#[test]
fn the_end_is_aligned_to_the_step() {
    // 1 h, step 15: 1_700_000_007 - (1_700_000_007 mod 15) = 1_700_000_007 - 12 = 1_699_999_995.
    // (1_700_000_007 = 15 * 113_333_333 + 12.)
    assert_eq!(MetricRange::Hour1.aligned_end(1_700_000_007), 1_699_999_995);
    // 6 h, step 87: 87 * 19_540_229 = 1_699_999_923, remainder 84, so 1_699_999_923.
    assert_eq!(
        MetricRange::Hours6.aligned_end(1_700_000_007),
        1_699_999_923
    );
    // An aligned time stays put.
    assert_eq!(MetricRange::Hour1.aligned_end(1_699_999_995), 1_699_999_995);
}

#[test]
fn every_query_has_a_unique_wire_name_that_reads_back() {
    let names: BTreeSet<&str> = MetricQuery::ALL.iter().map(|q| q.wire()).collect();
    assert_eq!(names.len(), MetricQuery::ALL.len());
    for query in MetricQuery::ALL {
        assert_eq!(MetricQuery::from_wire(query.wire()), Some(query));
    }
    // No nearest match: an unknown or free-text name is refused.
    assert_eq!(MetricQuery::from_wire("rate(foo[5m])"), None);
    assert_eq!(MetricQuery::from_wire("CPU_USAGE"), None);
}

#[test]
fn units_scopes_and_exporters_follow_the_design() {
    use MetricQuery as Q;
    // Design: pod CPU and node CPU in millicores; memory, free space and volumes in bytes;
    // network and disk as bytes per second; restarts, OOM kills, reasons and pod counts as counts.
    assert_eq!(Q::CpuUsage.unit(), MetricUnit::Millicores);
    assert_eq!(Q::CpuUsed.unit(), MetricUnit::Millicores);
    assert_eq!(Q::MemoryWorkingSet.unit(), MetricUnit::Bytes);
    assert_eq!(Q::VolumeCapacityBytes.unit(), MetricUnit::Bytes);
    assert_eq!(Q::NetRx.unit(), MetricUnit::BytesPerSecond);
    assert_eq!(Q::FsWrite.unit(), MetricUnit::BytesPerSecond);
    assert_eq!(Q::Restarts.unit(), MetricUnit::Count);
    assert_eq!(Q::PodCount.unit(), MetricUnit::Count);
    // Prometheus reports CPU in cores: 1 core = 1000 millicores, a scale of 10^3.
    assert_eq!(MetricUnit::Millicores.scale(), 3);
    assert_eq!(MetricUnit::Bytes.scale(), 0);
    // Design: cAdvisor for container CPU, memory, network, disk; kube-state-metrics for
    // restarts, OOM kills, reasons and pods per node; node-exporter for node figures; kubelet
    // volume stats for PVCs.
    assert_eq!(Q::MemoryWorkingSet.exporter(), Exporter::Cadvisor);
    assert_eq!(Q::OomKills.exporter(), Exporter::KubeStateMetrics);
    assert_eq!(Q::FsFree.exporter(), Exporter::NodeExporter);
    assert_eq!(Q::VolumeUsedBytes.exporter(), Exporter::Kubelet);
    assert_eq!(Q::PodCount.scope(), MetricScope::Node);
    assert_eq!(Q::VolumeUsedBytes.scope(), MetricScope::Pvc);
    assert_eq!(Q::LastTerminatedReason.scope(), MetricScope::Pod);
}

#[test]
fn only_control_plane_cannot_reach_offers_a_port_forward() {
    // Owner decision 2026-12-01: one click, only after the API server could not reach the pod.
    let endpoint = PrometheusEndpoint {
        namespace: "monitoring".into(),
        service: "prometheus-k8s".into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
    };
    let every = [
        MetricsSourceStatus::NotChecked,
        MetricsSourceStatus::Detected { candidates: vec![] },
        MetricsSourceStatus::Configured(endpoint),
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: None,
        },
        MetricsSourceStatus::ProxyForbidden { detail: "x".into() },
        MetricsSourceStatus::BackendAuthRefused { status: 403 },
        MetricsSourceStatus::ControlPlaneCannotReach { detail: "x".into() },
        MetricsSourceStatus::Unreachable { detail: "x".into() },
        MetricsSourceStatus::ExportersMissing { which: vec![] },
        MetricsSourceStatus::Off,
    ];
    let offering: Vec<bool> = every
        .iter()
        .map(MetricsSourceStatus::offers_port_forward)
        .collect();
    assert_eq!(
        offering,
        vec![
            false, false, false, false, false, false, true, false, false, false
        ]
    );
}

#[test]
fn the_port_forward_choice_is_stored_for_the_context() {
    let endpoint = PrometheusEndpoint {
        namespace: "monitoring".into(),
        service: "prometheus-k8s".into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
    };
    assert_eq!(MetricsSource::default(), MetricsSource::Auto);
    assert_eq!(MetricsTransport::default(), MetricsTransport::ServiceProxy);
    assert_eq!(
        MetricsSource::choose_port_forward(&endpoint),
        MetricsSource::InCluster {
            namespace: "monitoring".into(),
            service: "prometheus-k8s".into(),
            port: 9090,
            transport: MetricsTransport::PortForward,
        }
    );
    // It survives a save and a load.
    let saved =
        serde_json::to_string(&MetricsSource::choose_port_forward(&endpoint)).unwrap_or_default();
    let loaded: Option<MetricsSource> = serde_json::from_str(&saved).ok();
    assert_eq!(loaded, Some(MetricsSource::choose_port_forward(&endpoint)));
}

#[test]
fn gaps_say_what_is_missing() {
    assert_eq!(
        MetricGap::SeriesDropped {
            series: vec!["{pod=\"a\"}".into(), "{pod=\"b\"}".into()]
        }
        .describe(),
        "2 series beyond 8 not shown: {pod=\"a\"}, {pod=\"b\"}"
    );
    assert_eq!(
        MetricGap::NonFiniteSamples {
            series: "{}".into(),
            count: 3
        }
        .describe(),
        "3 samples of {} were not finite (NaN or infinite)"
    );
}
