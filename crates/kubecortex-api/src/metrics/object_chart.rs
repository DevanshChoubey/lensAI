//! Charts whose lines are not a pod's containers (Wave 17): a node's whole-node series and
//! mountpoints, a workload's pods with the workload's own total, and two queries drawn on one
//! chart (network rx and tx, filesystem read and write, volume used and capacity).
//!
//! Same rules as [`super::build_chart`]: integers only, runs never joined, gaps named. A header
//! is never a sum of drawn lines unless every line is drawn and adding them means something
//! (owner decisions 14 and 21).

use std::collections::BTreeMap;

use kubecortex_core::{MetricQuery, MetricSeries};

use super::chart::{ChartHeader, ChartModel, Drawn, RangeReply, Started, assemble};

/// Which label names a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineLabel {
    /// One whole-object series (node CPU, a pod's filesystem total): named by the prefix alone.
    Whole,
    /// The `pod` label (a workload's pods).
    Pod,
    /// The `mountpoint` label (a node's filesystems).
    Mountpoint,
    /// The `interface` label (a pod's network).
    Interface,
}

impl LineLabel {
    fn key(self) -> Option<&'static str> {
        match self {
            Self::Whole => None,
            Self::Pod => Some("pod"),
            Self::Mountpoint => Some("mountpoint"),
            Self::Interface => Some("interface"),
        }
    }
}

/// A line's name: `prefix`, then the label's value; a series without the label is named by
/// its labels as `{k="v",...}` (never guessed).
fn line_name(labels: &BTreeMap<String, String>, label: LineLabel, prefix: &str) -> String {
    let own = label.key().map(|key| {
        labels.get(key).cloned().unwrap_or_else(|| {
            let inner: Vec<String> = labels.iter().map(|(k, v)| format!("{k}=\"{v}\"")).collect();
            format!("{{{}}}", inner.join(","))
        })
    });
    match (prefix.is_empty(), own) {
        (_, None) => prefix.to_owned(),
        (true, Some(own)) => own,
        (false, Some(own)) => format!("{prefix} {own}"),
    }
}

fn drawn<'a>(
    query: MetricQuery,
    reply: &'a RangeReply,
    label: LineLabel,
    prefix: &str,
    dashed: bool,
) -> Vec<Drawn<'a>> {
    let mut out: Vec<Drawn<'a>> = reply
        .answer
        .series
        .iter()
        .map(|s| Drawn {
            name: line_name(&s.labels, label, prefix),
            series: s,
            shown: query.shown(),
            dashed,
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn hidden_of(reply: &RangeReply, label: LineLabel, prefix: &str) -> Vec<String> {
    let mut hidden: Vec<String> = reply
        .dropped
        .iter()
        .map(|l| line_name(l, label, prefix))
        .collect();
    hidden.sort();
    hidden
}

/// A chart of one query whose lines are named by `label`: a node's CPU used, memory available
/// and pod count (`Whole`), or its filesystems (`Mountpoint`, header "no total": mounts can share
/// a device, so their sum is not a figure).
#[must_use]
pub fn build_object_chart(
    query: MetricQuery,
    reply: &RangeReply,
    label: LineLabel,
    started: Option<Started>,
) -> ChartModel {
    let lines = drawn(query, reply, label, "", false);
    let hidden = hidden_of(reply, label, "");
    let header = match label {
        LineLabel::Mountpoint => Some(ChartHeader::NoTotal),
        LineLabel::Whole | LineLabel::Pod | LineLabel::Interface => None,
    };
    assemble(query, reply, &lines, hidden, started, header)
}

/// A workload chart: one line per pod from `pods` (the eight highest peaks, the rest named),
/// and the header from `total`, the workload's own query, at its latest sample. Never the sum
/// of the drawn lines (owner decision 21).
#[must_use]
pub fn build_workload_chart(
    query: MetricQuery,
    pods: &RangeReply,
    total: &RangeReply,
    started: Option<Started>,
) -> ChartModel {
    let lines = drawn(query, pods, LineLabel::Pod, "", false);
    let hidden = hidden_of(pods, LineLabel::Pod, "");
    let latest = total
        .answer
        .series
        .iter()
        .filter_map(|s| s.points.last())
        .max_by_key(|p| p.at_millis);
    let header = match (total.answer.series.len(), latest) {
        (1, Some(p)) => ChartHeader::WorkloadTotal {
            value: p.value,
            at_millis: p.at_millis,
        },
        // A total query answers one series; none, or several, is no figure.
        (_, Some(_) | None) => ChartHeader::NoWorkloadTotal,
    };
    let mut chart = assemble(query, pods, &lines, hidden, started, Some(header));
    // The header is on the chart too: "sampled T" is the newest sample shown, total included.
    if let ChartHeader::WorkloadTotal { at_millis, .. } = chart.header {
        chart.sampled_at_millis = chart.sampled_at_millis.max(Some(at_millis));
    }
    chart
}

/// One side of a two-query chart.
#[derive(Debug, Clone, Copy)]
pub struct PairSide<'a> {
    /// The query.
    pub query: MetricQuery,
    /// Its answer.
    pub reply: &'a RangeReply,
    /// The word before each line's name ("rx", "read", "used").
    pub prefix: &'a str,
    /// Drawn dashed (a capacity line).
    pub dashed: bool,
}

/// Two queries on one chart, `first`'s lines then `second`'s, over `first`'s window. The header
/// is each line's own value at the latest time every line has one ("latest rx 419 tx 275"),
/// never a sum; for a volume (`at_end`), only a sample at the window's end counts.
#[must_use]
pub fn build_pair_chart(
    first: PairSide<'_>,
    second: PairSide<'_>,
    label: LineLabel,
    started: Option<Started>,
    at_end: bool,
) -> ChartModel {
    let mut lines = drawn(first.query, first.reply, label, first.prefix, first.dashed);
    lines.extend(drawn(
        second.query,
        second.reply,
        label,
        second.prefix,
        second.dashed,
    ));
    let mut hidden = hidden_of(first.reply, label, first.prefix);
    hidden.extend(hidden_of(second.reply, label, second.prefix));
    let series: Vec<&MetricSeries> = lines.iter().map(|d| d.series).collect();
    let end = i64::try_from(first.reply.end_seconds)
        .unwrap_or(i64::MAX)
        .saturating_mul(1000);
    let header = latest_of(&series, at_end.then_some(end));
    assemble(
        first.query,
        first.reply,
        &lines,
        hidden,
        started,
        Some(header),
    )
}

/// Each series' value at the latest time all have one (or at `only_at`, when set).
fn latest_of(series: &[&MetricSeries], only_at: Option<i64>) -> ChartHeader {
    let none = if only_at.is_some() {
        ChartHeader::NoSampleAtEnd
    } else {
        ChartHeader::NoSamples
    };
    let Some((first, rest)) = series.split_first() else {
        return none;
    };
    let common = first.points.iter().rev().map(|p| p.at_millis).find(|at| {
        only_at.is_none_or(|end| *at == end)
            && rest
                .iter()
                .all(|s| s.points.iter().any(|q| q.at_millis == *at))
    });
    let Some(at) = common else {
        return none;
    };
    let values = series
        .iter()
        .filter_map(|s| s.points.iter().find(|p| p.at_millis == at).map(|p| p.value))
        .collect();
    ChartHeader::Latest {
        values,
        at_millis: at,
    }
}
