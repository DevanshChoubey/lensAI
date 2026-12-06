//! Metrics history from an in-cluster Prometheus (Wave 16, `docs/plans/wave-16.md`): the named
//! query table, the capability probe, and the conversion of answers into KubeCortex AI's units.
//!
//! Nothing here takes a `PromQL` string from a caller: queries are named by
//! [`kubecortex_core::MetricQuery`], and no model-facing tool reaches free `PromQL`.

mod chart;
mod convert;
mod object_chart;
mod queries;
mod source;

pub use chart::{
    ChartHeader, ChartLine, ChartModel, GapKind, GapSpan, Hover, HoverRow, RangeReply, StartReason,
    Started, build_chart,
};
pub use convert::{
    FailureVerdict, MetricAnswer, classify_failure, convert_range, convert_range_with_dropped,
    present_counts, present_names,
};
pub use object_chart::{
    LineLabel, PairSide, build_object_chart, build_pair_chart, build_workload_chart,
};
pub use queries::{
    ProbeVerdict, QueryRefusal, RequiredSeries, probe_promql, probe_unlabelled_promql,
    probe_verdict, probe_verdict_counted, promql, promql_by_pod, rate_window_seconds,
    required_series, second_probe,
};
pub(crate) use source::candidate;
pub use source::{SourceCheck, check_failure, query_failure, wants_port_forward_review};

#[cfg(test)]
mod tests_chart;
#[cfg(test)]
mod tests_convert;
#[cfg(all(test, feature = "fixtures"))]
mod tests_fixture_objects;
#[cfg(test)]
mod tests_object_chart;
#[cfg(test)]
mod tests_queries;
#[cfg(test)]
mod tests_source;
