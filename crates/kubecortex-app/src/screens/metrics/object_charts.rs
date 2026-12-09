//! Chart models from raw answers, shared by every Metrics tab: one query per chart, two queries
//! on one chart (network rx/tx, filesystem read/write, volume used/capacity), and a workload's
//! pods with the workload's own total (Wave 17). A chart is a model only from a value; anything
//! else is the reason it is not drawn (rule A1).

use super::card::Unanswered;
use kubecortex_api::{
    ChartModel, LineLabel, PairSide, RangeReply, Started, build_object_chart, build_pair_chart,
    build_workload_chart,
};
use kubecortex_core::{MetricQuery, QueryResult};
use std::time::SystemTime;

/// One chart: the query it is titled by and its model, or why there is none.
pub(crate) type Drawn = (MetricQuery, Result<ChartModel, Unanswered>);

/// Why `answer` is not a value, when it is not.
pub(crate) fn unanswered_of<T>(answer: &QueryResult<T>) -> Option<Unanswered> {
    match answer {
        QueryResult::Value(_) => None,
        QueryResult::Unsupported { reason } => Some(Unanswered::Unsupported(reason.clone())),
        QueryResult::Error(error) => Some(Unanswered::Error(error.message.clone())),
    }
}

/// The answer to `query` among `charts`, when it was asked.
pub(crate) fn answer_for(
    charts: &[(MetricQuery, QueryResult<RangeReply>)],
    query: MetricQuery,
) -> Option<&QueryResult<RangeReply>> {
    charts.iter().find(|(q, _)| *q == query).map(|(_, a)| a)
}

/// The model of one answer, built by `build` from the value.
pub(crate) fn one_model(
    query: MetricQuery,
    answer: Option<&QueryResult<RangeReply>>,
    build: impl FnOnce(&RangeReply) -> ChartModel,
) -> Drawn {
    let model = match answer {
        None => Err(Unanswered::Error("not asked".to_owned())),
        Some(QueryResult::Value(reply)) => Ok(build(&reply.value)),
        Some(other) => Err(unanswered_of(other).unwrap_or(Unanswered::Error(String::new()))),
    };
    (query, model)
}

/// One side of a two-query chart, before it is answered.
pub(crate) struct PairAsk<'a> {
    /// The query.
    pub(crate) query: MetricQuery,
    /// Its answer, when asked.
    pub(crate) answer: Option<&'a QueryResult<RangeReply>>,
    /// The word before each line's name.
    pub(crate) prefix: &'a str,
    /// Drawn dashed.
    pub(crate) dashed: bool,
}

/// Two queries on one chart, titled by the first. When either side is not a value, the chart is
/// that side's reason: a pair is never drawn half.
pub(crate) fn pair_model(
    first: &PairAsk<'_>,
    second: &PairAsk<'_>,
    label: LineLabel,
    started: Option<Started>,
    at_end: bool,
) -> Drawn {
    let side = |ask: &PairAsk<'_>| match ask.answer {
        None => Err(Unanswered::Error("not asked".to_owned())),
        Some(QueryResult::Value(reply)) => Ok(reply.value.clone()),
        Some(other) => Err(unanswered_of(other).unwrap_or(Unanswered::Error(String::new()))),
    };
    let model = match (side(first), side(second)) {
        (Ok(a), Ok(b)) => Ok(build_pair_chart(
            PairSide {
                query: first.query,
                reply: &a,
                prefix: first.prefix,
                dashed: first.dashed,
            },
            PairSide {
                query: second.query,
                reply: &b,
                prefix: second.prefix,
                dashed: second.dashed,
            },
            label,
            started,
            at_end,
        )),
        (Err(why), _) | (Ok(_), Err(why)) => Err(why),
    };
    (first.query, model)
}

/// A workload chart: the pods' lines from `pods` and the header from `total`, the workload's
/// own query. A total that is not a value gives "no workload total", never a sum of the lines.
pub(crate) fn workload_model(
    query: MetricQuery,
    pods: Option<&QueryResult<RangeReply>>,
    total: Option<&QueryResult<RangeReply>>,
    started: Option<Started>,
) -> Drawn {
    one_model(query, pods, |pods| {
        let no_total = || {
            let mut empty = pods.clone();
            empty.answer.series.clear();
            empty.dropped.clear();
            empty
        };
        let total = match total {
            Some(QueryResult::Value(reply)) => reply.value.clone(),
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => no_total(),
        };
        build_workload_chart(query, pods, &total, started)
    })
}

/// A node chart: filesystems one line per mountpoint, the rest one whole-node line.
pub(crate) fn node_model(
    query: MetricQuery,
    answer: Option<&QueryResult<RangeReply>>,
    started: Option<Started>,
) -> Drawn {
    let label = match query {
        MetricQuery::FsFree => LineLabel::Mountpoint,
        MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::PodCount
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes
        | MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled
        | MetricQuery::PodOwners => LineLabel::Whole,
    };
    one_model(query, answer, |reply| {
        build_object_chart(query, reply, label, started)
    })
}

/// How many seconds ago the answer was read, when every chart came from the cache.
pub(crate) fn cached_age(
    read_at: Option<SystemTime>,
    cached: bool,
    now: SystemTime,
) -> Option<u64> {
    if !cached {
        return None;
    }
    let at = read_at?;
    Some(now.duration_since(at).map_or(0, |d| d.as_secs()))
}
