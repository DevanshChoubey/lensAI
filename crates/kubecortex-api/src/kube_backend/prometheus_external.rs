//! Wave 36: the same source check, capability probe and range queries as `prometheus.rs`, over an
//! address the user typed instead of a Service in the cluster. No Kubernetes client is involved;
//! the answers go through the same parsers, so every read means the same thing over either.

use super::reads::{read_scoped, read_value};
use crate::backend::BoxFuture;
use crate::external::ExternalEnv;
use crate::external::secret::Secret;
use crate::metrics::{
    ProbeVerdict, RangeReply, SourceCheck, convert_range_with_dropped, present_counts,
    present_names, probe_promql, probe_verdict, probe_verdict_counted, promql, promql_by_pod,
    second_probe,
};
use kubecortex_core::{
    Clock, ContextId, Exporter, ExternalFailure, ExternalPrometheus, ExternalTest, MetricQuery,
    MetricsSourceStatus, PrometheusEndpoint, QueryError, QueryErrorKind, QueryResult, Target,
};
use kubecortex_kube::prometheus::{self as prom, PrometheusError, RangeRequest};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The path asked when the build information is not served (Amazon Managed Service for
/// Prometheus, some proxies): any Prometheus-compatible server answers `vector(1)`.
const FALLBACK: &str = "/api/v1/query?query=vector%281%29";

struct Ask {
    env: Arc<ExternalEnv>,
    context: ContextId,
    config: ExternalPrometheus,
    typed: Option<Secret>,
}

impl Ask {
    async fn get(&self, suffix: &str) -> Result<serde_json::Value, ExternalFailure> {
        let credentials = self
            .env
            .credentials(&self.config.auth, self.context.as_str(), self.typed.clone())
            .await
            .map_err(|error| ExternalFailure::CredentialsUnavailable {
                detail: error.to_string(),
            })?;
        self.env
            .sender
            .get(&self.config.url, suffix, &credentials)
            .await
    }

    async fn instant(&self, text: &str) -> Result<prom::InstantAnswer, ExternalFailure> {
        let suffix = prom::instant_query_suffix(text);
        let body = self.get(&suffix).await?;
        prom::parse_instant(&body).map_err(|error| shape(&suffix, &error))
    }

    /// The build information, or when that is not served, a trivial query: whether a
    /// Prometheus-compatible server answers, its version when it says, and the path that did.
    async fn reachable(&self) -> Result<(Option<String>, &'static str), ExternalFailure> {
        let first = match self.get(prom::BUILDINFO_PATH).await {
            Ok(body) => match prom::parse_buildinfo(&body) {
                Ok(info) => return Ok((info.version, prom::BUILDINFO_PATH)),
                Err(error) => shape(prom::BUILDINFO_PATH, &error),
            },
            Err(failure) => failure,
        };
        match first {
            ExternalFailure::NotPrometheus { .. } => {}
            ExternalFailure::Refused { .. }
            | ExternalFailure::CannotConnect { .. }
            | ExternalFailure::QueryRefused { .. }
            | ExternalFailure::Offline
            | ExternalFailure::CredentialsUnavailable { .. } => return Err(first),
        }
        match self.get(FALLBACK).await {
            Ok(body) => match prom::parse_instant(&body) {
                Ok(_) => Ok((None, FALLBACK)),
                Err(_) => Err(first),
            },
            // A refusal or no answer on the second ask is the truer story; anything else keeps
            // the first path's words.
            Err(
                second @ (ExternalFailure::Refused { .. } | ExternalFailure::CannotConnect { .. }),
            ) => Err(second),
            Err(
                ExternalFailure::NotPrometheus { .. }
                | ExternalFailure::QueryRefused { .. }
                | ExternalFailure::Offline
                | ExternalFailure::CredentialsUnavailable { .. },
            ) => Err(first),
        }
    }
}

/// A Prometheus-shaped parse failure as the address's failure.
fn shape(path: &str, error: &PrometheusError) -> ExternalFailure {
    if let PrometheusError::Query { error_type, error } = error {
        // Prometheus answered, in its own envelope: it is not "not Prometheus".
        return ExternalFailure::QueryRefused {
            detail: format!("{error_type}: {error}"),
        };
    }
    ExternalFailure::NotPrometheus {
        path: path.to_owned(),
        detail: error.to_string(),
    }
}

fn target(context: &ContextId, config: &ExternalPrometheus) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: "Prometheus".to_owned(),
        name: Some(config.url.clone()),
    }
}

/// A failed read as a query error that says what happened and that nothing was guessed.
pub(super) fn query_error(
    context: &ContextId,
    config: &ExternalPrometheus,
    failure: &ExternalFailure,
) -> QueryError {
    let (kind, message) = match failure {
        ExternalFailure::Refused { status } => (
            QueryErrorKind::Forbidden,
            format!("the address refused the credentials (HTTP {status})"),
        ),
        ExternalFailure::CannotConnect { detail } => (
            QueryErrorKind::ConnectionFailed,
            format!("no answer from the address: {detail}"),
        ),
        ExternalFailure::NotPrometheus { path, detail } => (
            QueryErrorKind::Other,
            format!("{path} did not answer as Prometheus does: {detail}"),
        ),
        ExternalFailure::QueryRefused { detail } => (
            QueryErrorKind::Other,
            format!("Prometheus refused the query ({detail})"),
        ),
        ExternalFailure::Offline => (
            QueryErrorKind::Unsupported,
            "Offline: the Offline switch is on, so nothing was sent to the address".to_owned(),
        ),
        ExternalFailure::CredentialsUnavailable { detail } => (
            QueryErrorKind::Other,
            format!("the credentials could not be read: {detail}"),
        ),
    };
    QueryError {
        kind,
        target: target(context, config),
        message,
    }
}

fn external_of(endpoint: &PrometheusEndpoint) -> Result<ExternalPrometheus, Box<QueryResult<()>>> {
    endpoint.external.clone().ok_or_else(|| {
        Box::new(QueryResult::Unsupported {
            reason: "the endpoint names no external address".to_owned(),
        })
    })
}

fn unsupported<T>() -> QueryResult<T> {
    QueryResult::Unsupported {
        reason: "the endpoint names no external address".to_owned(),
    }
}

/// The source check.
pub(super) fn check(
    env: Arc<ExternalEnv>,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
) -> BoxFuture<QueryResult<SourceCheck>> {
    let context = context.clone();
    let flavour = endpoint.flavour;
    let config = external_of(endpoint);
    Box::pin(async move {
        let Ok(config) = config else {
            return unsupported();
        };
        let ask = Ask {
            env,
            context,
            config,
            typed: None,
        };
        let status = match ask.reachable().await {
            Ok((version, _)) => MetricsSourceStatus::Reachable { flavour, version },
            Err(failure) => MetricsSourceStatus::ExternalFailed(failure),
        };
        read_value(SourceCheck {
            status,
            forwarded: None,
        })
    })
}

/// The capability probe over a list of queries: the exporters (or the series) missing.
async fn probe_with(ask: &Ask, queries: &[MetricQuery]) -> Result<ProbeVerdict, ExternalFailure> {
    let Some(text) = probe_promql(queries) else {
        return Ok(probe_verdict(queries, &BTreeSet::new()));
    };
    let present = present_names(&ask.instant(&text).await?);
    let verdict = probe_verdict(queries, &present);
    let Some(second) = second_probe(queries, &verdict) else {
        return Ok(verdict);
    };
    let counts = present_counts(&ask.instant(&second).await?);
    Ok(probe_verdict_counted(queries, &present, &counts))
}

/// The capability probe.
pub(super) fn probe(
    env: Arc<ExternalEnv>,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
    queries: Vec<MetricQuery>,
) -> BoxFuture<QueryResult<ProbeVerdict>> {
    let context = context.clone();
    let config = external_of(endpoint);
    Box::pin(async move {
        let Ok(config) = config else {
            return unsupported();
        };
        let ask = Ask {
            env,
            context: context.clone(),
            config: config.clone(),
            typed: None,
        };
        match probe_with(&ask, &queries).await {
            Ok(verdict) => read_value(verdict),
            Err(failure) => QueryResult::Error(query_error(&context, &config, &failure)),
        }
    })
}

/// One range query.
pub(super) fn query_range(
    env: Arc<ExternalEnv>,
    clock: Arc<dyn Clock>,
    context: &ContextId,
    endpoint: &PrometheusEndpoint,
    ask: super::prometheus::RangeAsk,
) -> BoxFuture<QueryResult<RangeReply>> {
    let context = context.clone();
    let config = external_of(endpoint);
    Box::pin(async move {
        let Ok(config) = config else {
            return unsupported();
        };
        let super::prometheus::RangeAsk {
            query,
            target: metric_target,
            range,
        } = ask;
        let text = match promql(query, &metric_target, range) {
            Ok(text) => text,
            Err(refusal) => {
                return QueryResult::Unsupported {
                    reason: refusal.to_string(),
                };
            }
        };
        let now = clock
            .now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let end = range.aligned_end(now);
        let start = end.saturating_sub(range.seconds());
        let step = range.step_seconds();
        let request = match RangeRequest::new(start, end, step) {
            Ok(r) => r,
            Err(error) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target: target(&context, &config),
                    message: PrometheusError::Range(error).to_string(),
                });
            }
        };
        let asker = Ask {
            env,
            context: context.clone(),
            config: config.clone(),
            typed: None,
        };
        let range_answer = |text: String| {
            let asker = &asker;
            let request = &request;
            async move {
                let suffix = prom::range_query_suffix(&text, request);
                let body = asker.get(&suffix).await?;
                prom::parse_range(&body).map_err(|error| shape(&suffix, &error))
            }
        };
        let mut read = range_answer(text).await;
        if let Ok(parsed) = &read
            && parsed.series.is_empty()
            && let Some(by_pod) = promql_by_pod(query, &metric_target, range)
        {
            read = range_answer(by_pod).await;
        }
        match read {
            Ok(parsed) => {
                let (answer, dropped) = convert_range_with_dropped(query, &parsed);
                let scope = answer.scope();
                read_scoped(
                    RangeReply {
                        start_seconds: start,
                        end_seconds: end,
                        step_seconds: step,
                        answer,
                        dropped,
                        forwarded: None,
                    },
                    scope,
                )
            }
            Err(failure) => QueryResult::Error(query_error(&context, &config, &failure)),
        }
    })
}

/// The exporters with a missing series, sorted and without repeats.
fn missing_exporters(verdict: &ProbeVerdict) -> Vec<Exporter> {
    let set: BTreeSet<Exporter> = verdict.missing.iter().map(|r| r.exporter).collect();
    set.into_iter().collect()
}

/// The Test button: the build information (or the fallback), then the probe, on the address and
/// credentials as typed. Reads the keychain only when `typed` is `None`; writes nothing.
pub(super) fn test(
    env: Arc<ExternalEnv>,
    context: &ContextId,
    config: ExternalPrometheus,
    typed: Option<Secret>,
    queries: Vec<MetricQuery>,
) -> BoxFuture<ExternalTest> {
    let context = context.clone();
    Box::pin(async move {
        let ask = Ask {
            env,
            context,
            config,
            typed,
        };
        let started = tokio::time::Instant::now();
        let (version, path) = match ask.reachable().await {
            Ok(found) => found,
            Err(failure) => return ExternalTest::Failed(failure),
        };
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let missing = match probe_with(&ask, &queries).await {
            Ok(verdict) => missing_exporters(&verdict),
            Err(failure) => return ExternalTest::Failed(failure),
        };
        ExternalTest::Reachable {
            version,
            path: path.to_owned(),
            elapsed_ms,
            missing,
        }
    })
}
