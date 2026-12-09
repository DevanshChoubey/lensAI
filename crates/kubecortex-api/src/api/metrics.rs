//! Wave 16 phase 1 on `Api`: each context's metrics source (detection, the check, the exporter
//! probe, the user's choices) and a pod's history and "now".
//!
//! Detection runs the first time a metrics screen opens on a context ([`Api::metrics_open`]) or
//! on "Check now"; never when a context opens and never when the source is Off. A detected
//! Service is never used until the user confirms it, and the transport only changes on the
//! user's click (owner decisions 2026-12-01).

use super::{Api, Ticket};
use crate::metrics::{ProbeVerdict, RangeReply, required_series};
use crate::settings::SettingsError;
use kubecortex_core::{
    ContextId, ExporterCheck, MetricQuery, MetricRange, MetricTarget, MetricsSource,
    MetricsSourceStatus, MetricsSourceView, MetricsTransport, ObjectRef, PodUsage,
    PrometheusCandidate, PrometheusEndpoint, PrometheusFlavour, QueryResult, UnreachableCause,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The charts the pod Metrics tab draws, in order (phase 1).
pub const POD_CHARTS: [MetricQuery; 3] = [
    MetricQuery::CpuUsage,
    MetricQuery::MemoryWorkingSet,
    MetricQuery::Restarts,
];

/// The pod Metrics tab's network and filesystem I/O charts (Wave 17): rx and tx per interface
/// are one chart, read and write another.
pub const POD_IO_CHARTS: [MetricQuery; 4] = [
    MetricQuery::NetRx,
    MetricQuery::NetTx,
    MetricQuery::PodFsRead,
    MetricQuery::PodFsWrite,
];

/// Every query any Metrics tab asks, probed together so the exporter rows and refusals cover
/// every tab.
pub const TAB_QUERIES: [MetricQuery; 13] = [
    MetricQuery::CpuUsage,
    MetricQuery::MemoryWorkingSet,
    MetricQuery::Restarts,
    MetricQuery::NetRx,
    MetricQuery::NetTx,
    MetricQuery::PodFsRead,
    MetricQuery::PodFsWrite,
    MetricQuery::CpuUsed,
    MetricQuery::MemAvailable,
    MetricQuery::FsFree,
    MetricQuery::PodCount,
    MetricQuery::VolumeUsedBytes,
    MetricQuery::PodOwners,
];

/// The words for a pod cAdvisor reports no filesystem I/O for (p02): not zero I/O.
pub const NO_POD_FS: &str = "cAdvisor reports no filesystem I/O for this pod: \
     container_fs_reads_bytes_total and container_fs_writes_bytes_total have no series for it.";

/// One context's state: a generation (a newer check wins), the view, and the probe's verdict.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    generation: u64,
    pub(super) view: MetricsSourceView,
    pub(super) verdict: Option<ProbeVerdict>,
}

/// Every context's metrics source, shared with the check tasks.
pub(crate) type MetricsSources = Arc<Mutex<BTreeMap<String, Entry>>>;

/// A pod's history: one answer per chart, from one endpoint over one range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodHistory {
    /// The source asked.
    pub endpoint: PrometheusEndpoint,
    /// The range asked.
    pub range: MetricRange,
    /// One answer per chart of [`POD_CHARTS`] then [`POD_IO_CHARTS`], in that order. A chart
    /// whose series the probe found missing is `Unsupported` naming the exporter, never an empty
    /// chart; filesystem I/O with no series at all is `Unsupported` ([`NO_POD_FS`]).
    pub charts: Vec<(MetricQuery, QueryResult<RangeReply>)>,
    /// When the source was read (the oldest read among the charts), when it was.
    pub read_at: Option<std::time::SystemTime>,
    /// Whether every chart came from the cache.
    pub cached: bool,
}

pub(super) fn lock(sources: &MetricsSources) -> std::sync::MutexGuard<'_, BTreeMap<String, Entry>> {
    sources.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The flavour to ask with: the detected candidate's, when the setting names one.
fn flavour_for(setting: &MetricsSource, candidates: &[PrometheusCandidate]) -> PrometheusFlavour {
    match setting {
        MetricsSource::InCluster {
            namespace,
            service,
            port,
            ..
        } => candidates
            .iter()
            .find(|c| &c.namespace == namespace && &c.service == service && c.port == *port)
            .map_or(PrometheusFlavour::Prometheus, |c| c.flavour),
        MetricsSource::Auto | MetricsSource::Off | MetricsSource::External(_) => {
            PrometheusFlavour::Prometheus
        }
    }
}

/// What the probe found, one row per exporter (cAdvisor, kube-state-metrics, node-exporter,
/// kubelet): the first of its metrics with no series, else the first it was probed for.
fn exporter_rows(verdict: &ProbeVerdict) -> Vec<ExporterCheck> {
    let mut rows: Vec<ExporterCheck> = Vec::new();
    for query in TAB_QUERIES {
        let required = required_series(query);
        let scraped = !verdict.missing.contains(&required);
        let unplaced = verdict
            .unlabelled
            .iter()
            .find(|(r, _)| *r == required)
            .map(|(_, count)| *count);
        match rows.iter_mut().find(|r| r.exporter == required.exporter) {
            Some(row) => {
                if row.scraped && !scraped {
                    required.metric.clone_into(&mut row.metric);
                    row.scraped = false;
                    row.unplaced = unplaced;
                }
            }
            None => rows.push(ExporterCheck {
                exporter: required.exporter,
                metric: required.metric.to_owned(),
                scraped,
                unplaced,
            }),
        }
    }
    rows
}

impl Api {
    fn metrics_setting(&self, context: &ContextId) -> MetricsSource {
        self.settings_store()
            .settings()
            .metrics_source(context.as_str())
    }

    /// The metrics source of `context` as the UI draws it. Reads nothing from the cluster.
    pub fn metrics_source(&self, context: &ContextId) -> MetricsSourceView {
        let setting = self.metrics_setting(context);
        match lock(&self.metrics_sources).get(context.as_str()) {
            Some(entry) => entry.view.clone(),
            None => MetricsSourceView::unchecked(setting),
        }
    }

    /// A metrics screen opened on `context`: detection (or the check of a set Service) runs if
    /// it has not run yet. Off runs nothing.
    pub fn metrics_open(&self, context: &ContextId) {
        let view = self.metrics_source(context);
        let fresh = match view.status {
            MetricsSourceStatus::NotChecked | MetricsSourceStatus::Configured(_) => {
                view.discover_error.is_none()
            }
            MetricsSourceStatus::NoneFound
            | MetricsSourceStatus::Detected { .. }
            | MetricsSourceStatus::Reachable { .. }
            | MetricsSourceStatus::ProxyForbidden { .. }
            | MetricsSourceStatus::BackendAuthRefused { .. }
            | MetricsSourceStatus::ControlPlaneCannotReach { .. }
            | MetricsSourceStatus::NoAnswerThroughProxy { .. }
            | MetricsSourceStatus::Unreachable { .. }
            | MetricsSourceStatus::ExportersMissing { .. }
            | MetricsSourceStatus::ExternalFailed(_)
            | MetricsSourceStatus::Off => false,
        };
        if fresh && !view.checking {
            self.metrics_check(context);
        }
    }

    /// "Check now": detection or the check runs again for `context`, whatever it found before.
    pub fn metrics_check(&self, context: &ContextId) {
        let setting = self.metrics_setting(context);
        let generation = {
            let mut sources = lock(&self.metrics_sources);
            let entry = sources.entry(context.0.clone()).or_insert_with(|| Entry {
                generation: 0,
                view: MetricsSourceView::unchecked(setting.clone()),
                verdict: None,
            });
            entry.generation = entry.generation.wrapping_add(1);
            let keep_candidates = std::mem::take(&mut entry.view.candidates);
            let keep_why = entry.view.port_forward_why.take();
            let keep_forwarded = entry.view.forwarded.take();
            entry.view = MetricsSourceView::unchecked(setting.clone());
            entry.view.candidates = keep_candidates;
            entry.view.port_forward_why = keep_why;
            entry.view.forwarded = keep_forwarded;
            entry.verdict = None;
            if matches!(setting, MetricsSource::Off) {
                entry.view.checked_at = Some(self.clock.now());
                return;
            }
            entry.view.checking = true;
            entry.generation
        };
        let backend = Arc::clone(&self.backend);
        let sources = Arc::clone(&self.metrics_sources);
        let clock = Arc::clone(&self.clock);
        let context = context.clone();
        let span = tracing::info_span!("metrics_check", context = %context);
        let _ignored = self.spawn_ticket(span, async move {
            let candidates = lock(&sources)
                .get(context.as_str())
                .map_or_else(Vec::new, |e| e.view.candidates.clone());
            let mut view = MetricsSourceView::unchecked(setting.clone());
            let mut verdict = None;
            match &setting {
                MetricsSource::Off => {}
                MetricsSource::Auto => match backend.prometheus_discover(&context).await {
                    QueryResult::Value(found) => {
                        view.candidates.clone_from(&found.value);
                        view.status = MetricsSourceStatus::from_discovery(found.value);
                    }
                    QueryResult::Unsupported { reason } => view.discover_error = Some(reason),
                    QueryResult::Error(error) => view.discover_error = Some(error.message),
                },
                MetricsSource::InCluster { .. } | MetricsSource::External(_) => {
                    view.candidates = candidates.clone();
                    let flavour = flavour_for(&setting, &candidates);
                    if let Some(endpoint) = setting.endpoint(flavour) {
                        view.endpoint = Some(endpoint.clone());
                        verdict = check_endpoint(&*backend, &context, endpoint, &mut view).await;
                    }
                }
            }
            view.checked_at = Some(clock.now());
            let mut all = lock(&sources);
            if let Some(entry) = all.get_mut(context.as_str())
                && entry.generation == generation
            {
                view.port_forward_why = entry.view.port_forward_why.take();
                if view.forwarded.is_none() {
                    view.forwarded = entry.view.forwarded.take();
                }
                entry.view = view;
                entry.verdict = verdict;
            }
        });
    }

    fn save_metrics_source(
        &self,
        context: &ContextId,
        source: MetricsSource,
    ) -> Result<(), SettingsError> {
        let key = context.0.clone();
        let before = self.metrics_setting(context);
        let keep = match &source {
            MetricsSource::External(e) => Some(crate::external::secrets::SecretKind::of(&e.auth)),
            MetricsSource::Auto | MetricsSource::InCluster { .. } | MetricsSource::Off => None,
        };
        self.settings_store().update(|s| {
            if matches!(source, MetricsSource::Auto) {
                s.metrics_sources.remove(&key);
            } else {
                s.metrics_sources.insert(key, source);
            }
        })?;
        // A secret kept for an External URL that is no longer the source, or whose sign-in
        // changed, does not stay in the keychain (rule D7). Off the calling thread: the keychain
        // blocks.
        if matches!(before, MetricsSource::External(_)) {
            self.forget_external_secrets_except(context, keep.flatten());
        }
        Ok(())
    }

    /// The user's choice of source mode for `context` (Auto, a Service, Off), saved and checked.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the settings file cannot be written; nothing changes then.
    pub fn set_metrics_source(
        &self,
        context: &ContextId,
        source: MetricsSource,
    ) -> Result<(), SettingsError> {
        self.save_metrics_source(context, source)?;
        if let Some(entry) = lock(&self.metrics_sources).get_mut(context.as_str()) {
            entry.view.port_forward_why = None;
            entry.view.forwarded = None;
        }
        self.metrics_check(context);
        Ok(())
    }

    /// The user confirmed `candidate` for `context`: saved, reached through the API server proxy
    /// first, and checked.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the settings file cannot be written.
    pub fn metrics_use_candidate(
        &self,
        context: &ContextId,
        candidate: &PrometheusCandidate,
    ) -> Result<(), SettingsError> {
        self.set_metrics_source(context, MetricsSource::use_candidate(candidate))
    }

    /// "Use port-forward instead": the same Service, by port-forward from now on (saved for the
    /// context), with the failure it followed kept as the reason. Only when the current state
    /// offers it; otherwise nothing changes and `Ok(false)` says so.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the settings file cannot be written.
    pub fn metrics_use_port_forward(&self, context: &ContextId) -> Result<bool, SettingsError> {
        let view = self.metrics_source(context);
        let Some(endpoint) = view.endpoint.clone() else {
            return Ok(false);
        };
        if !view.status.offers_port_forward() {
            return Ok(false);
        }
        let why = match &view.status {
            MetricsSourceStatus::ControlPlaneCannotReach { detail, .. } => {
                format!("the API server proxy could not reach the pod ({detail})")
            }
            MetricsSourceStatus::NoAnswerThroughProxy { seconds, .. } => {
                format!("the API server proxy gave no answer in {seconds} s")
            }
            MetricsSourceStatus::ProxyForbidden { detail, .. } => {
                format!("the API server proxy is not allowed ({detail})")
            }
            MetricsSourceStatus::NotChecked
            | MetricsSourceStatus::NoneFound
            | MetricsSourceStatus::Detected { .. }
            | MetricsSourceStatus::Configured(_)
            | MetricsSourceStatus::Reachable { .. }
            | MetricsSourceStatus::BackendAuthRefused { .. }
            | MetricsSourceStatus::Unreachable { .. }
            | MetricsSourceStatus::ExportersMissing { .. }
            | MetricsSourceStatus::ExternalFailed(_)
            | MetricsSourceStatus::Off => return Ok(false),
        };
        self.save_metrics_source(context, MetricsSource::choose_port_forward(&endpoint))?;
        if let Some(entry) = lock(&self.metrics_sources).get_mut(context.as_str()) {
            entry.view.port_forward_why = Some(why);
        }
        self.metrics_check(context);
        Ok(true)
    }

    /// "Try the API server proxy again": the same Service, through the proxy (saved).
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the settings file cannot be written.
    pub fn metrics_use_proxy(&self, context: &ContextId) -> Result<(), SettingsError> {
        match self.metrics_setting(context) {
            MetricsSource::InCluster {
                namespace,
                service,
                port,
                ..
            } => self.set_metrics_source(
                context,
                MetricsSource::InCluster {
                    namespace,
                    service,
                    port,
                    transport: MetricsTransport::ServiceProxy,
                },
            ),
            MetricsSource::Auto | MetricsSource::Off | MetricsSource::External(_) => Ok(()),
        }
    }

    /// The pod's history over `range` from the context's source; `None` when the source cannot
    /// be asked (the view says why). Charts the probe found unsupported are `Unsupported`.
    pub fn pod_metrics_history(
        &self,
        pod: &ObjectRef,
        range: MetricRange,
    ) -> Option<Ticket<PodHistory>> {
        let asker = self.asker(&pod.context)?;
        let pod = pod.clone();
        let span = tracing::info_span!("pod_metrics_history", pod = %pod.name);
        Some(self.spawn_ticket(span, async move {
            let (mut read_at, mut cached) = (None, true);
            let mut charts = Vec::with_capacity(POD_CHARTS.len() + POD_IO_CHARTS.len());
            for query in POD_CHARTS.into_iter().chain(POD_IO_CHARTS) {
                let fetched = asker
                    .ask(query, MetricTarget::Pod(pod.clone()), range)
                    .await;
                super::metrics_objects::note_read(&mut read_at, &mut cached, &fetched);
                charts.push((query, fetched.result));
            }
            no_pod_fs(&mut charts);
            PodHistory {
                endpoint: asker.endpoint.clone(),
                range,
                charts,
                cached: cached && read_at.is_some(),
                read_at,
            }
        }))
    }

    /// The pod's usage now, from metrics-server (never from Prometheus).
    pub fn pod_usage_now(&self, pod: &ObjectRef) -> Ticket<QueryResult<PodUsage>> {
        let fut = self.backend.pod_usage_now(pod);
        let span = tracing::info_span!("pod_usage_now", pod = %pod.name);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(fut.await, clock.as_ref())
        })
    }
}

/// Filesystem I/O with no series for either direction is not zero I/O: both become
/// `Unsupported` with [`NO_POD_FS`] (p02).
fn no_pod_fs(charts: &mut [(MetricQuery, QueryResult<RangeReply>)]) {
    let empty = |q: MetricQuery, charts: &[(MetricQuery, QueryResult<RangeReply>)]| {
        charts.iter().any(|(query, answer)| {
            *query == q
                && matches!(answer, QueryResult::Value(reply) if reply.value.answer.series.is_empty())
        })
    };
    if empty(MetricQuery::PodFsRead, charts) && empty(MetricQuery::PodFsWrite, charts) {
        for (query, answer) in charts.iter_mut() {
            if matches!(query, MetricQuery::PodFsRead | MetricQuery::PodFsWrite) {
                *answer = QueryResult::Unsupported {
                    reason: NO_POD_FS.to_owned(),
                };
            }
        }
    }
}

/// Checks `endpoint` and, when it answers, probes the pod charts' series. Returns the verdict.
async fn check_endpoint(
    backend: &dyn crate::ClusterBackend,
    context: &ContextId,
    endpoint: PrometheusEndpoint,
    view: &mut MetricsSourceView,
) -> Option<ProbeVerdict> {
    match backend.prometheus_check(context, endpoint.clone()).await {
        QueryResult::Value(found) => {
            view.status = found.value.status;
            view.forwarded = found.value.forwarded;
        }
        QueryResult::Unsupported { reason } => {
            view.status = MetricsSourceStatus::Unreachable {
                cause: UnreachableCause::Other,
                detail: reason,
            };
            return None;
        }
        QueryResult::Error(error) => {
            view.status = MetricsSourceStatus::Unreachable {
                cause: UnreachableCause::Other,
                detail: error.message,
            };
            return None;
        }
    }
    if !matches!(view.status, MetricsSourceStatus::Reachable { .. }) {
        return None;
    }
    match backend
        .prometheus_probe(context, endpoint, TAB_QUERIES.to_vec())
        .await
    {
        QueryResult::Value(found) => {
            let verdict = found.value;
            view.exporters = exporter_rows(&verdict);
            if let Some(missing) = verdict.status() {
                view.status = missing;
            }
            Some(verdict)
        }
        // The probe could not run: the source still answers; charts are asked and say what
        // they get.
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}
