//! Node, workload and two-query charts (Wave 17). Every expected value is derived by hand from
//! the inputs written next to it; none is copied from the engine's output.

use std::collections::BTreeMap;

use kubecortex_core::{MetricPoint, MetricQuery, MetricSeries, MetricUnit, ShownUnit};

use super::chart::{ChartHeader, GapKind, RangeReply, StartReason, Started};
use super::convert::MetricAnswer;
use super::object_chart::{
    LineLabel, PairSide, build_object_chart, build_pair_chart, build_workload_chart,
};

/// Window: 1000 s to 1600 s at 60 s steps, 11 sample times `1_000_000` ms .. `1_600_000` ms.
fn t(i: i64) -> i64 {
    1_000_000 + i * 60_000
}

fn series(labels: &[(&str, &str)], unit: MetricUnit, points: &[(i64, i64)]) -> MetricSeries {
    MetricSeries {
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        unit,
        points: points
            .iter()
            .map(|&(i, value)| MetricPoint {
                at_millis: t(i),
                value,
            })
            .collect(),
    }
}

fn reply(series: Vec<MetricSeries>, dropped: &[(&str, &str)]) -> RangeReply {
    RangeReply {
        start_seconds: 1000,
        end_seconds: 1600,
        step_seconds: 60,
        answer: MetricAnswer {
            series,
            gaps: Vec::new(),
        },
        dropped: dropped
            .iter()
            .map(|(k, v)| BTreeMap::from([((*k).to_owned(), (*v).to_owned())]))
            .collect(),
        forwarded: None,
    }
}

const GIB: i64 = 1024 * 1024 * 1024;

#[test]
fn the_workload_header_is_its_own_total_never_the_sum_of_drawn_lines() {
    // Two drawn pods at 100m and 200m (sum 300m), one pod hidden; the total query says 999m
    // at its latest sample (index 10). The header must be 999, not 300.
    let pods = reply(
        vec![
            series(&[("pod", "web-b")], MetricUnit::Millicores, &[(10, 200)]),
            series(&[("pod", "web-a")], MetricUnit::Millicores, &[(10, 100)]),
        ],
        &[("pod", "web-old")],
    );
    let total = reply(
        vec![series(&[], MetricUnit::Millicores, &[(9, 990), (10, 999)])],
        &[],
    );
    let chart = build_workload_chart(MetricQuery::CpuUsage, &pods, &total, None);
    assert_eq!(
        chart.header,
        ChartHeader::WorkloadTotal {
            value: 999,
            at_millis: t(10)
        }
    );
    let names: Vec<&str> = chart.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["web-a", "web-b"]);
    assert_eq!(chart.hidden, ["web-old"]);
    // No total series: no figure.
    let empty = reply(Vec::new(), &[]);
    let chart = build_workload_chart(MetricQuery::CpuUsage, &pods, &empty, None);
    assert_eq!(chart.header, ChartHeader::NoWorkloadTotal);
}

#[test]
fn a_workload_chart_is_sampled_when_its_total_was_even_if_the_drawn_pods_ended_earlier() {
    // The drawn pods (an old ReplicaSet's, kept by the cap) end at index 4; the pods that run
    // now are hidden, and the workload's own total has a sample at index 10. The source line's
    // "sampled T" is the newest sample on the chart, header included: t(10), not t(4).
    let pods = reply(
        vec![series(
            &[("pod", "web-old-a")],
            MetricUnit::Count,
            &[(3, 0), (4, 0)],
        )],
        &[("pod", "web-new-b")],
    );
    let total = reply(vec![series(&[], MetricUnit::Count, &[(10, 0)])], &[]);
    let chart = build_workload_chart(MetricQuery::Restarts, &pods, &total, None);
    assert_eq!(chart.sampled_at_millis, Some(t(10)));
    // With no total, only the drawn lines date it.
    let chart = build_workload_chart(MetricQuery::Restarts, &pods, &reply(Vec::new(), &[]), None);
    assert_eq!(chart.sampled_at_millis, Some(t(4)));
}

#[test]
fn network_lines_are_prefixed_by_direction_and_the_header_never_sums() {
    // rx eth0 ends 419 KiB/s (429_056 B/s), tx eth0 ends 275 KiB/s (281_600 B/s), both at 10.
    let rx = reply(
        vec![series(
            &[("interface", "eth0")],
            MetricUnit::BytesPerSecond,
            &[(9, 1), (10, 429_056)],
        )],
        &[],
    );
    let tx = reply(
        vec![series(
            &[("interface", "eth0")],
            MetricUnit::BytesPerSecond,
            &[(10, 281_600)],
        )],
        &[],
    );
    let chart = build_pair_chart(
        PairSide {
            query: MetricQuery::NetRx,
            reply: &rx,
            prefix: "rx",
            dashed: false,
        },
        PairSide {
            query: MetricQuery::NetTx,
            reply: &tx,
            prefix: "tx",
            dashed: false,
        },
        LineLabel::Interface,
        None,
        false,
    );
    let names: Vec<&str> = chart.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["rx eth0", "tx eth0"]);
    assert_eq!(
        chart.header,
        ChartHeader::Latest {
            values: vec![429_056, 281_600],
            at_millis: t(10)
        }
    );
    assert_eq!(chart.shown, ShownUnit::KibPerSecond);
}

#[test]
fn a_volume_header_needs_a_sample_at_the_end_and_capacity_is_dashed_and_rounds_down() {
    let used = reply(
        vec![series(
            &[],
            MetricUnit::Bytes,
            &[(9, 15 * GIB), (10, 15 * GIB)],
        )],
        &[],
    );
    let capacity = reply(
        vec![series(
            &[],
            MetricUnit::Bytes,
            &[(9, 20 * GIB), (10, 20 * GIB)],
        )],
        &[],
    );
    let side = |query, reply, prefix, dashed| PairSide {
        query,
        reply,
        prefix,
        dashed,
    };
    let chart = build_pair_chart(
        side(MetricQuery::VolumeUsedBytes, &used, "used", false),
        side(
            MetricQuery::VolumeCapacityBytes,
            &capacity,
            "capacity",
            true,
        ),
        LineLabel::Whole,
        None,
        true,
    );
    assert_eq!(chart.lines[0].name, "used");
    assert_eq!(chart.lines[0].shown, ShownUnit::GibTenthsUp);
    assert!(!chart.lines[0].dashed);
    assert_eq!(chart.lines[1].name, "capacity");
    assert_eq!(chart.lines[1].shown, ShownUnit::GibTenthsDown);
    assert!(chart.lines[1].dashed);
    assert_eq!(
        chart.header,
        ChartHeader::Latest {
            values: vec![15 * GIB, 20 * GIB],
            at_millis: t(10)
        }
    );
    // Derived: peak 20 GiB, shown in whole GiB 20; nice(20 + 20/12 = 21) = 50 (1, 2, 5 x 10).
    // 50 is even, so ticks 0, 25 GiB, 50 GiB.
    assert_eq!(chart.y_max, 50 * GIB);
    assert_eq!(chart.y_ticks, vec![0, 25 * GIB, 50 * GIB]);

    // Used stops at 9: no sample at the window's end, so no figure (never the older one).
    let short = reply(vec![series(&[], MetricUnit::Bytes, &[(9, 15 * GIB)])], &[]);
    let chart = build_pair_chart(
        side(MetricQuery::VolumeUsedBytes, &short, "used", false),
        side(
            MetricQuery::VolumeCapacityBytes,
            &capacity,
            "capacity",
            true,
        ),
        LineLabel::Whole,
        None,
        true,
    );
    assert_eq!(chart.header, ChartHeader::NoSampleAtEnd);
}

#[test]
fn filesystems_are_named_by_mountpoint_and_have_no_total() {
    let free = reply(
        vec![
            series(
                &[("device", "/dev/nvme0n1p1"), ("mountpoint", "/")],
                MetricUnit::Bytes,
                &[(10, 30 * GIB)],
            ),
            series(
                &[
                    ("device", "/dev/nvme1n1"),
                    ("mountpoint", "/var/lib/kubelet"),
                ],
                MetricUnit::Bytes,
                &[(10, 60 * GIB)],
            ),
        ],
        &[("mountpoint", "/boot")],
    );
    let chart = build_object_chart(MetricQuery::FsFree, &free, LineLabel::Mountpoint, None);
    let names: Vec<&str> = chart.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["/", "/var/lib/kubelet"]);
    assert_eq!(chart.header, ChartHeader::NoTotal);
    assert_eq!(chart.hidden, ["/boot"]);
}

#[test]
fn a_leading_run_names_what_started_inside_the_window() {
    // First sample at index 3; the node joined at t(2) + 1 ms, after the first sample time
    // t(0): "no data before" carries the node's reason. Joined before t(0): the source's.
    let cpu = reply(
        vec![series(&[], MetricUnit::Millicores, &[(3, 5), (10, 5)])],
        &[],
    );
    let joined = Started {
        at_millis: t(2) + 1,
        reason: StartReason::NodeJoined,
    };
    let chart = build_object_chart(MetricQuery::CpuUsed, &cpu, LineLabel::Whole, Some(joined));
    assert_eq!(
        chart.gaps[0].kind,
        GapKind::NoDataBefore(StartReason::NodeJoined)
    );
    let old = Started {
        at_millis: t(0) - 1,
        reason: StartReason::NodeJoined,
    };
    let chart = build_object_chart(MetricQuery::CpuUsed, &cpu, LineLabel::Whole, Some(old));
    assert_eq!(
        chart.gaps[0].kind,
        GapKind::NoDataBefore(StartReason::SourceHasNothingOlder)
    );
    // A whole-object series is named by its (empty) prefix: one line, single "latest".
    assert_eq!(chart.lines[0].name, "");
}
