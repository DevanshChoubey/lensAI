//! Wave 17 on `Api`: node, workload and claim history from the context's Prometheus, through
//! the history cache, and their "now" from metrics-server and the API. The app builds the charts
//! from the answers (`metrics::build_object_chart`, `build_workload_chart`, `build_pair_chart`);
//! every refusal here is `Unsupported` with its reason, never an empty chart (rule A1).

use super::metrics::{Entry, MetricsSources, lock};
use super::metrics_cache::{CacheKey, Fetched, RangeCache};
use super::{Api, Ticket};
use crate::ClusterBackend;
use crate::metrics::{ProbeVerdict, RangeReply};
use kubecortex_core::{
    ClaimPhase, Clock, ContextId, MetricQuery, MetricRange, MetricTarget, NodeNow, ObjectRef,
    PodNow, PodPhase, PrometheusEndpoint, PvcFacts, QueryResult, WorkloadNow, WorkloadOwners,
    WorkloadPod,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// The node Metrics tab's charts, in order.
pub const NODE_CHARTS: [MetricQuery; 4] = [
    MetricQuery::CpuUsed,
    MetricQuery::MemAvailable,
    MetricQuery::FsFree,
    MetricQuery::PodCount,
];

/// The workload Metrics tab's charts, in order (each has a per-pod and a total answer).
pub const WORKLOAD_CHARTS: [MetricQuery; 3] = [
    MetricQuery::CpuUsage,
    MetricQuery::MemoryWorkingSet,
    MetricQuery::Restarts,
];

/// The claim Metrics tab's one chart: used against capacity.
pub const PVC_CHARTS: [MetricQuery; 2] = [
    MetricQuery::VolumeUsedBytes,
    MetricQuery::VolumeCapacityBytes,
];

/// What a node, workload or claim Metrics tab draws under "History".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectBody {
    /// One answer per chart query; for workloads also the workload's own total per query and
    /// the pods the API resolved (so pods with no series can be named).
    Charts {
        /// One answer per query, in the tab's order.
        charts: Vec<(MetricQuery, QueryResult<RangeReply>)>,
        /// Workloads only: the total per query (its own query, never a sum of lines).
        totals: Vec<(MetricQuery, QueryResult<RangeReply>)>,
        /// Workloads only: the owners and the pods they have now.
        owners: Option<(WorkloadOwners, Vec<WorkloadPod>)>,
    },
    /// The claim has no bound volume yet (Pending): not zero use.
    NoVolume {
        /// The claim's phase.
        phase: ClaimPhase,
    },
    /// The whole tab cannot be drawn, and why (kube-state-metrics missing for a workload).
    Unsupported {
        /// The reason, as shown.
        reason: String,
    },
    /// The API read the tab needs first (the workload's owners, the claim) failed.
    Unread {
        /// The error, as reported.
        message: String,
    },
}

/// A node's, workload's or claim's history over one range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectHistory {
    /// The source asked.
    pub endpoint: PrometheusEndpoint,
    /// The range asked.
    pub range: MetricRange,
    /// When the source was read (the oldest read among the charts), when it was.
    pub read_at: Option<SystemTime>,
    /// Whether every chart came from the cache.
    pub cached: bool,
    /// What to draw.
    pub body: ObjectBody,
}

/// The words for a workload whose pods Prometheus cannot attribute (w06).
#[must_use]
pub fn no_pod_owner_reason(workload: &str) -> String {
    format!(
        "kube-state-metrics not scraped: kube_pod_owner has no series, so Prometheus cannot tell \
         which pods belong to {workload}. KubeCortex AI matches pods to a workload through owner \
         references, never by name."
    )
}

/// The words for a claim whose volume stats are missing (v05).
pub const NO_VOLUME_STATS: &str = "Kubelet volume stats not scraped: \
     kubelet_volume_stats_used_bytes and kubelet_volume_stats_capacity_bytes have no series.";

/// Everything an ask needs, cloned into the ticket.
#[derive(Clone)]
pub(super) struct Asker {
    pub(super) backend: Arc<dyn ClusterBackend>,
    pub(super) cache: Arc<RangeCache>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) sources: MetricsSources,
    pub(super) context: ContextId,
    pub(super) endpoint: PrometheusEndpoint,
    pub(super) verdict: Option<ProbeVerdict>,
}

/// The cache's source key for a context and endpoint; [`Api::metrics_read_again`] forgets by
/// its context prefix.
pub(super) fn source_key(context: &ContextId, endpoint: &PrometheusEndpoint) -> String {
    // An external address is told apart by its URL and how it signs in, so a switch from a
    // Service to a URL (or to another URL, or another login) never serves the old history.
    let external = endpoint
        .external
        .as_ref()
        .map_or_else(String::new, |e| format!("{}|{}", e.url, e.auth.kind()));
    format!(
        "{}/{}/{}/{}/{:?}/{external}",
        context.as_str(),
        endpoint.namespace,
        endpoint.service,
        endpoint.port,
        endpoint.transport
    )
}

impl Asker {
    /// One query through the cache, or `Unsupported` when the probe refused it.
    pub(super) async fn ask(
        &self,
        query: MetricQuery,
        target: MetricTarget,
        range: MetricRange,
    ) -> Fetched {
        if let Some(reason) = self.verdict.as_ref().and_then(|v| v.refusal(query)) {
            return Fetched {
                result: QueryResult::Unsupported { reason },
                read_at: self.clock.now(),
                cached: false,
            };
        }
        let key = CacheKey {
            source: source_key(&self.context, &self.endpoint),
            ask: format!("{query:?}|{target:?}|{range:?}|{}", range.step_seconds()),
        };
        let backend = Arc::clone(&self.backend);
        let context = self.context.clone();
        let endpoint = self.endpoint.clone();
        let step = Duration::from_secs(range.step_seconds());
        let fetched = self
            .cache
            .get(self.clock.as_ref(), &key, step, move || {
                backend.prometheus_query_range(&context, endpoint, query, target, range)
            })
            .await;
        if let QueryResult::Value(reply) = &fetched.result
            && let Some(forwarded) = &reply.value.forwarded
            && let Some(entry) = lock(&self.sources).get_mut(self.context.as_str())
        {
            entry.view.forwarded = Some(forwarded.clone());
        }
        fetched
    }
}

/// Folds one fetch into the history's read time and cached flag.
pub(super) fn note_read(read_at: &mut Option<SystemTime>, cached: &mut bool, fetched: &Fetched) {
    *read_at = Some(read_at.map_or(fetched.read_at, |t| t.min(fetched.read_at)));
    *cached = *cached && fetched.cached;
}

fn history(
    asker: &Asker,
    range: MetricRange,
    read_at: Option<SystemTime>,
    cached: bool,
    body: ObjectBody,
) -> ObjectHistory {
    ObjectHistory {
        endpoint: asker.endpoint.clone(),
        range,
        read_at,
        cached: cached && read_at.is_some(),
        body,
    }
}

impl Api {
    /// The asker for `context`, when its source can be asked.
    pub(super) fn asker(&self, context: &ContextId) -> Option<Asker> {
        let (view, verdict) = {
            let sources = lock(&self.metrics_sources);
            let entry: &Entry = sources.get(context.as_str())?;
            (entry.view.clone(), entry.verdict.clone())
        };
        if !view.can_query() {
            return None;
        }
        Some(Asker {
            backend: Arc::clone(&self.backend),
            cache: Arc::clone(&self.metrics_cache),
            clock: Arc::clone(&self.clock),
            sources: Arc::clone(&self.metrics_sources),
            context: context.clone(),
            endpoint: view.endpoint?,
            verdict,
        })
    }

    /// "Read again": forgets the context's cached history, so the next ask reads the source.
    pub fn metrics_read_again(&self, context: &ContextId) {
        self.metrics_cache.forget(&format!("{}/", context.as_str()));
    }

    /// A node's history over `range`; `None` when the source cannot be asked (the view says
    /// why).
    pub fn node_metrics_history(
        &self,
        context: &ContextId,
        node: &str,
        range: MetricRange,
    ) -> Option<Ticket<ObjectHistory>> {
        let asker = self.asker(context)?;
        let node = node.to_owned();
        let span = tracing::info_span!("node_metrics_history", node = %node);
        Some(self.spawn_ticket(span, async move {
            let (mut read_at, mut cached) = (None, true);
            let mut charts = Vec::with_capacity(NODE_CHARTS.len());
            for query in NODE_CHARTS {
                let fetched = asker
                    .ask(query, MetricTarget::Node(node.clone()), range)
                    .await;
                note_read(&mut read_at, &mut cached, &fetched);
                charts.push((query, fetched.result));
            }
            let body = ObjectBody::Charts {
                charts,
                totals: Vec::new(),
                owners: None,
            };
            history(&asker, range, read_at, cached, body)
        }))
    }

    /// A claim's history over `range`: "no volume yet" while it is not Bound.
    pub fn pvc_metrics_history(
        &self,
        claim: &ObjectRef,
        range: MetricRange,
    ) -> Option<Ticket<ObjectHistory>> {
        let asker = self.asker(&claim.context)?;
        let claim = claim.clone();
        let span = tracing::info_span!("pvc_metrics_history", claim = %claim.name);
        Some(self.spawn_ticket(span, async move {
            let facts = match asker.backend.pvc_facts(&claim).await {
                QueryResult::Value(found) => found.value,
                QueryResult::Unsupported { reason } => {
                    return history(
                        &asker,
                        range,
                        None,
                        false,
                        ObjectBody::Unsupported { reason },
                    );
                }
                QueryResult::Error(error) => {
                    let body = ObjectBody::Unread {
                        message: error.message,
                    };
                    return history(&asker, range, None, false, body);
                }
            };
            match facts.phase {
                ClaimPhase::Bound => {}
                phase @ (ClaimPhase::Pending | ClaimPhase::Lost | ClaimPhase::Other(_)) => {
                    return history(&asker, range, None, false, ObjectBody::NoVolume { phase });
                }
            }
            let refused = PVC_CHARTS
                .iter()
                .any(|q| asker.verdict.as_ref().and_then(|v| v.refusal(*q)).is_some());
            let (mut read_at, mut cached) = (None, true);
            let mut charts = Vec::with_capacity(PVC_CHARTS.len());
            for query in PVC_CHARTS {
                if refused {
                    charts.push((
                        query,
                        QueryResult::Unsupported {
                            reason: NO_VOLUME_STATS.to_owned(),
                        },
                    ));
                    continue;
                }
                let fetched = asker
                    .ask(query, MetricTarget::Pvc(claim.clone()), range)
                    .await;
                note_read(&mut read_at, &mut cached, &fetched);
                charts.push((query, fetched.result));
            }
            let body = ObjectBody::Charts {
                charts,
                totals: Vec::new(),
                owners: None,
            };
            history(&asker, range, read_at, cached, body)
        }))
    }

    /// A workload's history over `range`: its pods resolved through owner references, one line
    /// per pod, and the workload's own total per chart.
    pub fn workload_metrics_history(
        &self,
        workload: &ObjectRef,
        range: MetricRange,
    ) -> Option<Ticket<ObjectHistory>> {
        let asker = self.asker(&workload.context)?;
        let workload = workload.clone();
        let span = tracing::info_span!("workload_metrics_history", workload = %workload.name);
        Some(self.spawn_ticket(span, async move {
            if asker
                .verdict
                .as_ref()
                .and_then(|v| v.refusal(MetricQuery::PodOwners))
                .is_some()
            {
                let body = ObjectBody::Unsupported {
                    reason: no_pod_owner_reason(&workload.name),
                };
                return history(&asker, range, None, false, body);
            }
            let resolution = match asker.backend.workload_pods(&workload).await {
                QueryResult::Value(found) => found.value,
                QueryResult::Unsupported { reason } => {
                    return history(
                        &asker,
                        range,
                        None,
                        false,
                        ObjectBody::Unsupported { reason },
                    );
                }
                QueryResult::Error(error) => {
                    let body = ObjectBody::Unread {
                        message: error.message,
                    };
                    return history(&asker, range, None, false, body);
                }
            };
            let (mut read_at, mut cached) = (None, true);
            let mut charts = Vec::with_capacity(WORKLOAD_CHARTS.len());
            let mut totals = Vec::with_capacity(WORKLOAD_CHARTS.len());
            for query in WORKLOAD_CHARTS {
                let pods = asker
                    .ask(
                        query,
                        MetricTarget::WorkloadPods(resolution.owners.clone()),
                        range,
                    )
                    .await;
                note_read(&mut read_at, &mut cached, &pods);
                let total = asker
                    .ask(
                        query,
                        MetricTarget::WorkloadTotal(resolution.owners.clone()),
                        range,
                    )
                    .await;
                note_read(&mut read_at, &mut cached, &total);
                charts.push((query, pods.result));
                totals.push((query, total.result));
            }
            let body = ObjectBody::Charts {
                charts,
                totals,
                owners: Some((resolution.owners, resolution.pods)),
            };
            history(&asker, range, read_at, cached, body)
        }))
    }

    /// A claim's phase, requested size and volume from the API (a PVC tab's "Now": metrics-server
    /// has no volume figures).
    pub fn pvc_facts(&self, claim: &ObjectRef) -> Ticket<QueryResult<PvcFacts>> {
        let fut = self.backend.pvc_facts(claim);
        let span = tracing::info_span!("pvc_facts", claim = %claim.name);
        self.spawn_ticket(span, fut)
    }

    /// A node's usage now from metrics-server. No metrics server stays unknown, never zero.
    pub fn node_usage_now(&self, context: &ContextId, node: &str) -> Ticket<NodeNow> {
        let fut = self.backend.node_metrics(context);
        let node = node.to_owned();
        let span = tracing::info_span!("node_usage_now", node = %node);
        self.spawn_ticket(span, async move {
            match fut.await {
                QueryResult::Value(all) => {
                    all.value
                        .into_iter()
                        .find(|u| u.node == node)
                        .map_or(NodeNow::NoSample, |u| NodeNow::Sample {
                            cpu_millis: u.cpu_millis,
                            memory_bytes: u.memory_bytes,
                            at: u.at,
                        })
                }
                QueryResult::Unsupported { .. } => NodeNow::NoMetricsServer,
                QueryResult::Error(error) => NodeNow::Unread(error.message),
            }
        })
    }

    /// A workload's usage now: the sum over all its current pods from metrics-server, or, when
    /// a pod has no sample, no total and each pod's own figure.
    pub fn workload_usage_now(&self, workload: &ObjectRef) -> Ticket<WorkloadNow> {
        let backend = Arc::clone(&self.backend);
        let workload = workload.clone();
        let span = tracing::info_span!("workload_usage_now", workload = %workload.name);
        self.spawn_ticket(span, async move {
            let pods = match backend.workload_pods(&workload).await {
                QueryResult::Value(found) => found.value.pods,
                QueryResult::Unsupported { reason } => return WorkloadNow::Unread(reason),
                QueryResult::Error(error) => return WorkloadNow::Unread(error.message),
            };
            usage_of(backend.as_ref(), &workload, pods).await
        })
    }
}

async fn usage_of(
    backend: &dyn ClusterBackend,
    workload: &ObjectRef,
    pods: Vec<WorkloadPod>,
) -> WorkloadNow {
    if pods.is_empty() {
        return WorkloadNow::NoPods;
    }
    let mut per_pod: Vec<PodNow> = Vec::new();
    let mut missing: Option<(String, PodPhase)> = None;
    let mut oldest: Option<SystemTime> = None;
    let mut unsupported = 0_usize;
    for pod in &pods {
        let reference = ObjectRef {
            context: workload.context.clone(),
            namespace: workload.namespace.clone(),
            kind: kubecortex_core::ResourceKind::Pod,
            name: pod.name.clone(),
        };
        match backend.pod_usage_now(&reference).await {
            QueryResult::Value(found) => {
                let u = found.value;
                oldest = Some(oldest.map_or(u.at, |t| t.min(u.at)));
                per_pod.push(PodNow {
                    pod: pod.name.clone(),
                    cpu_millis: u.cpu_millis,
                    memory_bytes: u.memory_bytes,
                });
            }
            QueryResult::Unsupported { .. } => {
                unsupported += 1;
                if missing.is_none() {
                    missing = Some((pod.name.clone(), pod.phase.clone()));
                }
            }
            QueryResult::Error(_) => {
                if missing.is_none() {
                    missing = Some((pod.name.clone(), pod.phase.clone()));
                }
            }
        }
    }
    // No pod answered and every one was Unsupported: there is no metrics server (a pod too
    // new for a sample answers the same 404, which cannot be told apart; pending).
    if per_pod.is_empty() && unsupported == pods.len() {
        return WorkloadNow::NoMetricsServer;
    }
    match (missing, oldest) {
        (None, Some(at)) => WorkloadNow::Total {
            cpu_millis: per_pod.iter().map(|p| p.cpu_millis).sum(),
            memory_bytes: per_pod.iter().map(|p| p.memory_bytes).sum(),
            pods: per_pod.len(),
            at,
        },
        (Some((name, phase)), _) => WorkloadNow::NoTotal {
            missing: name,
            missing_phase: phase,
            per_pod,
        },
        (None, None) => WorkloadNow::NoPods,
    }
}
