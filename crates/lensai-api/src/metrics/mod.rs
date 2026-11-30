//! Metrics history from an in-cluster Prometheus (Wave 16, `docs/plans/wave-16.md`): the named
//! query table, the capability probe, and the conversion of answers into lensAI's units.
//!
//! Nothing here takes a `PromQL` string from a caller: queries are named by
//! [`lensai_core::MetricQuery`], and no model-facing tool reaches free `PromQL`.

mod convert;
mod queries;

pub use convert::{FailureVerdict, MetricAnswer, classify_failure, convert_range, present_names};
pub use queries::{
    ProbeVerdict, QueryRefusal, RequiredSeries, probe_promql, probe_verdict, promql,
    rate_window_seconds, required_series,
};

#[cfg(test)]
mod tests_convert;
#[cfg(test)]
mod tests_queries;
