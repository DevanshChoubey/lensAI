//! Metrics types (Wave 16). Provenance: `derived` from `docs/plans/wave-16.md` (owner decisions
//! 2026-12-01) and the range limits in `kubecortex-registry/src/extensions/providers.rs:37-45`
//! (range 5 min to 7 d, step at least 15 s, at most 250 points, at most 8 series). Every number is
//! worked by hand below.

use super::*;
use std::collections::BTreeSet;

#[test]
fn steps_are_worked_by_hand() {
    // Owner decision 2026-12-01: raw = max(15, ceil(range / 250)), then rounded up to the next
    // ladder value (15, 30, 60, 90, 120, 300, 360, 600, 900, 1800, 2400, 3600):
    // 15 m = 900 s, 900 / 250 = 3.6 -> 4, max with 15 -> 15; ladder -> 15.
    // 1 h = 3600 s, 14.4 -> 15; ladder -> 15.
    // 6 h = 21600 s, 86.4 -> 87; next ladder value -> 90 (90 s).
    // 24 h = 86400 s, 345.6 -> 346; next ladder value -> 360 (6 m).
    // 7 d = 604800 s, 2419.2 -> 2420; 2400 is below it, so the next ladder value is 3600 (1 h).
    // (40 m = 2400 s would give 604800 / 2400 = 252 -> 253 points, over the limit of 250.)
    let steps: Vec<(u64, u64)> = MetricRange::ALL
        .into_iter()
        .map(|r| (r.seconds(), r.step_seconds()))
        .collect();
    assert_eq!(
        steps,
        vec![
            (900, 15),
            (3600, 15),
            (21_600, 90),
            (86_400, 360),
            (604_800, 3600)
        ]
    );
}

#[test]
fn every_step_is_on_the_ladder() {
    for range in MetricRange::ALL {
        assert!(STEP_LADDER.contains(&range.step_seconds()), "{range:?}");
    }
}

#[test]
fn no_range_has_more_than_250_points() {
    // Points from start to end inclusive: floor(range / step) + 1.
    // 900/15 = 60 -> 61; 3600/15 = 240 -> 241; 21600/90 = 240 -> 241;
    // 86400/360 = 240 -> 241; 604800/3600 = 168 -> 169.
    let points: Vec<u64> = MetricRange::ALL
        .into_iter()
        .map(|r| r.seconds() / r.step_seconds() + 1)
        .collect();
    assert_eq!(points, vec![61, 241, 241, 241, 169]);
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
    // 6 h, step 90: 90 * 18_888_888 = 1_699_999_920, remainder 87, so 1_699_999_920.
    assert_eq!(
        MetricRange::Hours6.aligned_end(1_700_000_007),
        1_699_999_920
    );
    // 7 d, step 3600: 3600 * 472_222 = 1_699_999_200, remainder 807, so 1_699_999_200.
    assert_eq!(MetricRange::Days7.aligned_end(1_700_000_007), 1_699_999_200);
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
fn port_forward_is_offered_only_where_the_owner_decided() {
    // Owner decisions 2026-12-01: one click after the API server could not reach the pod or after
    // a forbidden proxy, in both cases only when a SelfSubjectAccessReview allowed
    // `pods/portforward`; never on a review that was denied or not made.
    let endpoint = PrometheusEndpoint {
        namespace: "monitoring".into(),
        service: "prometheus-k8s".into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport: MetricsTransport::ServiceProxy,
        external: None,
    };
    let every = [
        MetricsSourceStatus::NotChecked,
        MetricsSourceStatus::NoneFound,
        MetricsSourceStatus::Detected {
            candidates: vec![candidate("prometheus-k8s")],
        },
        MetricsSourceStatus::Configured(endpoint),
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: None,
        },
        MetricsSourceStatus::ProxyForbidden {
            detail: "x".into(),
            port_forward: PortForwardAccess::Allowed,
        },
        MetricsSourceStatus::ProxyForbidden {
            detail: "x".into(),
            port_forward: PortForwardAccess::Denied,
        },
        MetricsSourceStatus::ProxyForbidden {
            detail: "x".into(),
            port_forward: PortForwardAccess::NotChecked,
        },
        MetricsSourceStatus::BackendAuthRefused { status: 403 },
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail: "x".into(),
            port_forward: PortForwardAccess::Allowed,
        },
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail: "x".into(),
            port_forward: PortForwardAccess::Denied,
        },
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail: "x".into(),
            port_forward: PortForwardAccess::NotChecked,
        },
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: 10,
            port_forward: PortForwardAccess::Allowed,
        },
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: 10,
            port_forward: PortForwardAccess::Denied,
        },
        MetricsSourceStatus::NoAnswerThroughProxy {
            seconds: 10,
            port_forward: PortForwardAccess::NotChecked,
        },
        MetricsSourceStatus::Unreachable {
            cause: crate::UnreachableCause::NoEndpoints,
            detail: "x".into(),
        },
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
            false, false, false, false, false, true, false, false, false, true, false, false, true,
            false, false, false, false, false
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
        external: None,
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

fn candidate(service: &str) -> PrometheusCandidate {
    PrometheusCandidate {
        namespace: "monitoring".into(),
        service: service.into(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
    }
}

#[test]
fn discovery_with_no_candidates_is_none_found_never_an_empty_detected() {
    // Owner decision 2026-12-01 (17): looked and found nothing is its own state.
    assert_eq!(
        MetricsSourceStatus::from_discovery(vec![]),
        MetricsSourceStatus::NoneFound
    );
    // Candidates come back sorted (rule A7): "b-prom" before "z-prom".
    assert_eq!(
        MetricsSourceStatus::from_discovery(vec![candidate("z-prom"), candidate("b-prom")]),
        MetricsSourceStatus::Detected {
            candidates: vec![candidate("b-prom"), candidate("z-prom")],
        }
    );
}

#[test]
fn bytes_are_shown_in_whole_mib_rounded_up() {
    // derived: the owner decision "values are integers (millicores, MiB, counts), rounded up"
    // (docs/plans/wave-16.md, design/mock/NOTES.md). 1 MiB = 1 048 576 B.
    assert_eq!(MetricUnit::Bytes.format(0), "0 MiB");
    assert_eq!(MetricUnit::Bytes.format(1), "1 MiB");
    assert_eq!(MetricUnit::Bytes.format(1_048_576), "1 MiB");
    assert_eq!(MetricUnit::Bytes.format(1_048_577), "2 MiB");
    // 240 MiB and one byte more.
    assert_eq!(MetricUnit::Bytes.format(251_658_241), "241 MiB");
    assert_eq!(MetricUnit::Millicores.format(205), "205m");
    assert_eq!(MetricUnit::Count.format(17), "17");
}

#[test]
fn a_proxy_that_gave_no_answer_keeps_its_seconds_and_access_when_saved_and_loaded() {
    // derived: the state is stored in the metrics-source view cache like its siblings, so it
    // must round-trip through serde unchanged.
    let status = MetricsSourceStatus::NoAnswerThroughProxy {
        seconds: 10,
        port_forward: PortForwardAccess::Allowed,
    };
    let saved = serde_json::to_string(&status).unwrap_or_default();
    let loaded: Option<MetricsSourceStatus> = serde_json::from_str(&saved).ok();
    assert_eq!(loaded, Some(status));
}
