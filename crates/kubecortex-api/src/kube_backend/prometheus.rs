//! Wave 16 phase 1 on the kube backend: detection, the source check, the capability probe and
//! range queries against an in-cluster Prometheus through the API server's service proxy or a
//! port-forward, and one pod's metrics-server "now".
//!
//! A port-forward goes to a ready pod behind the Service (`forwards::forward_pods`). The pod
//! used is remembered per Service; when it is no longer ready or the forward breaks, the next
//! request moves to another ready pod behind the same Service and says so
//! (`ForwardedPod::replaced`, owner answer 2026-12-01). The transport itself never changes here.

use super::access_review::{Verdict, review};
use super::classify::query_error;
use super::cluster_info::NO_METRICS;
use super::convert::parse_time;
use super::forwards::forward_pods;
use super::kube_error::call;
use super::reads::{read_scoped, read_value};
use crate::backend::BoxFuture;
use crate::metrics::{
    FailureVerdict, ProbeVerdict, RangeReply, SourceCheck, candidate, check_failure,
    convert_range_with_dropped, present_counts, present_names, probe_promql, probe_verdict,
    probe_verdict_counted, promql, promql_by_pod, query_failure, second_probe,
    wants_port_forward_review,
};
use kubecortex_core::{
    Clock, ContextId, ForwardedPod, MetricQuery, MetricRange, MetricTarget, MetricsSourceStatus,
    MetricsTransport, NodeUsage, ObjectRef, PodUsage, PortForwardAccess, PrometheusCandidate,
    PrometheusEndpoint, QueryError, QueryErrorKind, QueryResult, ReplacedPod, ResourceKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::authorization::v1::ResourceAttributes;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::kube::api::GetParams;
use kubecortex_kube::kube::core::Request;
use kubecortex_kube::kube::{Api, Client};
use kubecortex_kube::prometheus::{self as prom, PrometheusError, RangeRequest, Via};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

/// The pod each port-forwarded Service last went to, by (context, namespace, service, port).
pub(super) type ForwardMemory = Arc<Mutex<BTreeMap<(String, String, String, u16), String>>>;

fn prom_target(context: &ContextId, endpoint: &PrometheusEndpoint) -> Target {
    Target {
        context: context.clone(),
        namespace: Some(endpoint.namespace.clone()),
        kind: "Prometheus".to_owned(),
        name: Some(endpoint.service.clone()),
    }
}

fn value<T>(value: T) -> QueryResult<T> {
    read_value(value)
}

async fn client(cache: &ClientCache, target: &Target) -> Result<Client, Box<QueryError>> {
    cache
        .get(&target.context.0)
        .await
        .map_err(|m| Box::new(query_error(target, &m)))
}

/// Detection: every Service that looks like a query API.
pub(super) fn discover(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<PrometheusCandidate>>> {
    let context = context.clone();
    Box::pin(async move {
        let target = Target {
            context: context.clone(),
            namespace: None,
            kind: "Service".to_owned(),
            name: None,
        };
        let client = match client(&cache, &target).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        match prom::discover(&client).await {
            Ok(found) => {
                let mut mapped: Vec<PrometheusCandidate> =
                    found.iter().filter_map(candidate).collect();
                mapped.sort();
                value(mapped)
            }
            Err(error) => QueryResult::Error(query_failure(&error, target)),
        }
    })
}

/// Where requests to an endpoint go: the shared bits a request needs.
struct Reach {
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    memory: ForwardMemory,
    context: ContextId,
    endpoint: PrometheusEndpoint,
}

impl Reach {
    fn key(&self) -> (String, String, String, u16) {
        (
            self.context.0.clone(),
            self.endpoint.namespace.clone(),
            self.endpoint.service.clone(),
            self.endpoint.port,
        )
    }

    fn remembered(&self) -> Option<String> {
        self.memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&self.key())
            .cloned()
    }

    fn remember(&self, pod: &str) {
        self.memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.key(), pod.to_owned());
    }

    /// GET `suffix`, by proxy or by port-forward, with the forwarded pod for a port-forward.
    async fn fetch(
        &self,
        client: &Client,
        suffix: &str,
    ) -> Result<(serde_json::Value, Option<ForwardedPod>), PrometheusError> {
        match self.endpoint.transport {
            MetricsTransport::ServiceProxy => {
                let via = Via::Proxy {
                    client,
                    namespace: &self.endpoint.namespace,
                    service: &self.endpoint.service,
                    port: i32::from(self.endpoint.port),
                };
                prom::fetch(via, suffix).await.map(|v| (v, None))
            }
            MetricsTransport::PortForward => self.forwarded(client, suffix).await,
            // Routed to `prometheus_external` before a `Reach` is built.
            MetricsTransport::External => Err(PrometheusError::Request(
                "an external address is not asked through the cluster".to_owned(),
            )),
        }
    }

    async fn ready_pods(&self) -> Result<Vec<crate::ForwardPod>, PrometheusError> {
        let service = ObjectRef {
            context: self.context.clone(),
            kind: ResourceKind::Service,
            namespace: Some(self.endpoint.namespace.clone()),
            name: self.endpoint.service.clone(),
        };
        forward_pods(Arc::clone(&self.cache), &service, self.endpoint.port)
            .await
            .map_err(|e| PrometheusError::Forward(e.message))
    }

    async fn forwarded(
        &self,
        client: &Client,
        suffix: &str,
    ) -> Result<(serde_json::Value, Option<ForwardedPod>), PrometheusError> {
        let pods: Api<Pod> = Api::namespaced(client.clone(), &self.endpoint.namespace);
        let ready = self.ready_pods().await?;
        let before = self.remembered();
        // The remembered pod while it is still ready; otherwise the first ready pod.
        let first = before
            .as_ref()
            .and_then(|name| ready.iter().find(|p| &p.name == name))
            .or_else(|| ready.first())
            .ok_or_else(|| {
                PrometheusError::Forward(format!(
                    "no ready pod behind service {}",
                    self.endpoint.service
                ))
            })?;
        let mut replaced = before
            .filter(|name| name != &first.name)
            .map(|previous| ReplacedPod {
                previous,
                at: self.clock.now(),
            });
        let mut used = first.clone();
        let mut answer = prom::fetch(
            Via::Forward {
                pods: &pods,
                pod: &used.name,
                port: used.port,
            },
            suffix,
        )
        .await;
        if matches!(answer, Err(PrometheusError::Forward(_))) {
            // The forward broke (the pod restarted or moved): one more try on another ready pod
            // behind the same Service.
            let again = self.ready_pods().await?;
            if let Some(other) = again.into_iter().find(|p| p.name != used.name) {
                replaced = Some(ReplacedPod {
                    previous: used.name.clone(),
                    at: self.clock.now(),
                });
                used = other;
                answer = prom::fetch(
                    Via::Forward {
                        pods: &pods,
                        pod: &used.name,
                        port: used.port,
                    },
                    suffix,
                )
                .await;
            }
        }
        self.remember(&used.name);
        answer.map(|v| {
            (
                v,
                Some(ForwardedPod {
                    pod: used.name,
                    replaced,
                }),
            )
        })
    }
}

/// The access review for `pods/portforward` in `namespace`. The verb asked is `create` (the
/// port-forward request is a POST to the subresource; provenance: pending, a live check of which
/// verb current API servers authorize is open). A failed review is `NotChecked`, never allowed.
async fn port_forward_access(client: Client, namespace: &str) -> PortForwardAccess {
    let attributes = ResourceAttributes {
        namespace: Some(namespace.to_owned()),
        verb: Some("create".to_owned()),
        resource: Some("pods".to_owned()),
        subresource: Some("portforward".to_owned()),
        ..ResourceAttributes::default()
    };
    match review(client, attributes).await {
        Ok(Ok(Verdict::Allowed)) => PortForwardAccess::Allowed,
        Ok(Ok(Verdict::Denied { .. })) => PortForwardAccess::Denied,
        Ok(Err(_)) | Err(_) => PortForwardAccess::NotChecked,
    }
}

/// The source check.
pub(super) fn check(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    memory: ForwardMemory,
    context: &ContextId,
    endpoint: PrometheusEndpoint,
) -> BoxFuture<QueryResult<SourceCheck>> {
    let context = context.clone();
    Box::pin(async move {
        let target = prom_target(&context, &endpoint);
        let client = match client(&cache, &target).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let reach = Reach {
            cache,
            clock,
            memory,
            context,
            endpoint: endpoint.clone(),
        };
        match reach.fetch(&client, prom::BUILDINFO_PATH).await {
            Ok((body, forwarded)) => match prom::parse_buildinfo(&body) {
                Ok(info) => value(SourceCheck {
                    status: MetricsSourceStatus::Reachable {
                        flavour: endpoint.flavour,
                        version: info.version,
                    },
                    forwarded,
                }),
                Err(error) => failed(
                    &error,
                    PortForwardAccess::NotChecked,
                    endpoint.transport,
                    target,
                ),
            },
            Err(error) => {
                let access = if wants_port_forward_review(&error, endpoint.transport) {
                    port_forward_access(client, &endpoint.namespace).await
                } else {
                    PortForwardAccess::NotChecked
                };
                failed(&error, access, endpoint.transport, target)
            }
        }
    })
}

fn failed(
    error: &PrometheusError,
    access: PortForwardAccess,
    transport: MetricsTransport,
    target: Target,
) -> QueryResult<SourceCheck> {
    match check_failure(error, access, transport) {
        FailureVerdict::Source(status) => value(SourceCheck {
            status,
            forwarded: None,
        }),
        FailureVerdict::ContextAuthExpired { message } => QueryResult::Error(QueryError {
            kind: QueryErrorKind::AuthExpired,
            target,
            message,
        }),
    }
}

/// The capability probe.
pub(super) fn probe(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    memory: ForwardMemory,
    context: &ContextId,
    endpoint: PrometheusEndpoint,
    queries: Vec<MetricQuery>,
) -> BoxFuture<QueryResult<ProbeVerdict>> {
    let context = context.clone();
    Box::pin(async move {
        let target = prom_target(&context, &endpoint);
        let Some(text) = probe_promql(&queries) else {
            return value(probe_verdict(&queries, &BTreeSet::new()));
        };
        let client = match client(&cache, &target).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let reach = Reach {
            cache,
            clock,
            memory,
            context,
            endpoint,
        };
        let present = match instant(&reach, &client, &text).await {
            Ok(answer) => present_names(&answer),
            Err(error) => return QueryResult::Error(query_failure(&error, target)),
        };
        // The second probe (n08 vs n09): only when a labelled series is missing.
        let verdict = probe_verdict(&queries, &present);
        let Some(second) = second_probe(&queries, &verdict) else {
            return value(verdict);
        };
        match instant(&reach, &client, &second).await {
            Ok(answer) => value(probe_verdict_counted(
                &queries,
                &present,
                &present_counts(&answer),
            )),
            Err(error) => QueryResult::Error(query_failure(&error, target)),
        }
    })
}

/// One instant query through `reach`.
async fn instant(
    reach: &Reach,
    client: &Client,
    text: &str,
) -> Result<prom::InstantAnswer, PrometheusError> {
    let suffix = prom::instant_query_suffix(text);
    let (body, _) = reach.fetch(client, &suffix).await?;
    prom::parse_instant(&body)
}

/// One range query through `reach`.
async fn range_answer(
    reach: &Reach,
    client: &Client,
    text: &str,
    request: &RangeRequest,
) -> Result<(prom::RangeAnswer, Option<ForwardedPod>), PrometheusError> {
    let suffix = prom::range_query_suffix(text, request);
    let (body, forwarded) = reach.fetch(client, &suffix).await?;
    Ok((prom::parse_range(&body)?, forwarded))
}

/// What one range query asks for.
pub(super) struct RangeAsk {
    /// The chart's query.
    pub query: MetricQuery,
    /// The pod or node it is about.
    pub target: MetricTarget,
    /// The time window.
    pub range: MetricRange,
}

/// One range query.
pub(super) fn query_range(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    memory: ForwardMemory,
    context: &ContextId,
    endpoint: PrometheusEndpoint,
    ask: RangeAsk,
) -> BoxFuture<QueryResult<RangeReply>> {
    let context = context.clone();
    let RangeAsk {
        query,
        target: metric_target,
        range,
    } = ask;
    Box::pin(async move {
        let target = prom_target(&context, &endpoint);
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
                return QueryResult::Error(query_failure(&PrometheusError::Range(error), target));
            }
        };
        let client = match client(&cache, &target).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let reach = Reach {
            cache,
            clock,
            memory,
            context,
            endpoint,
        };
        let mut read = range_answer(&reach, &client, &text, &request).await;
        if let Ok((parsed, _)) = &read
            && parsed.series.is_empty()
            && let Some(by_pod) = promql_by_pod(query, &metric_target, range)
        {
            read = range_answer(&reach, &client, &by_pod, &request).await;
        }
        match read {
            Ok((parsed, forwarded)) => {
                let (answer, dropped) = convert_range_with_dropped(query, &parsed);
                let scope = answer.scope();
                read_scoped(
                    RangeReply {
                        start_seconds: start,
                        end_seconds: end,
                        step_seconds: step,
                        answer,
                        dropped,
                        forwarded,
                    },
                    scope,
                )
            }
            Err(error) => QueryResult::Error(query_failure(&error, target)),
        }
    })
}

#[derive(Deserialize)]
struct PodMetrics {
    timestamp: String,
    containers: Vec<ContainerMetrics>,
}

#[derive(Deserialize)]
struct ContainerMetrics {
    name: String,
    usage: Usage,
}

#[derive(Deserialize)]
struct Usage {
    cpu: String,
    memory: String,
}

/// One pod's usage from a `PodMetrics` body: the containers summed exactly. A container whose
/// quantity is not exact fails the read naming it (a skipped container would understate the pod).
pub(super) fn parse_pod_metrics(body: &str, pod: &ObjectRef) -> Result<PodUsage, String> {
    let metrics: PodMetrics = serde_json::from_str(body)
        .map_err(|e| format!("the metrics answer is not a PodMetrics: {e}"))?;
    let at = parse_time(&metrics.timestamp)
        .ok_or_else(|| format!("timestamp {:?} is not RFC 3339", metrics.timestamp))?;
    let mut cpu_millis: u64 = 0;
    let mut memory_bytes: u64 = 0;
    for container in &metrics.containers {
        let usage = NodeUsage::parse(
            &container.name,
            &container.usage.cpu,
            &container.usage.memory,
            at,
        )
        .map_err(|e| format!("container {}: {e}", container.name))?;
        cpu_millis = cpu_millis
            .checked_add(usage.cpu_millis)
            .ok_or_else(|| "the pod's CPU does not fit".to_owned())?;
        memory_bytes = memory_bytes
            .checked_add(usage.memory_bytes)
            .ok_or_else(|| "the pod's memory does not fit".to_owned())?;
    }
    Ok(PodUsage {
        pod: pod.clone(),
        cpu_millis,
        memory_bytes,
        at,
    })
}

/// One pod's metrics-server "now".
pub(super) fn pod_usage_now(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
) -> BoxFuture<QueryResult<PodUsage>> {
    let pod = pod.clone();
    Box::pin(async move {
        let target = Target {
            context: pod.context.clone(),
            namespace: pod.namespace.clone(),
            kind: "PodMetrics".to_owned(),
            name: Some(pod.name.clone()),
        };
        let Some(namespace) = pod.namespace.as_deref() else {
            return QueryResult::Error(query_error(&target, "a pod needs a namespace"));
        };
        let client = match client(&cache, &target).await {
            Ok(c) => c,
            Err(e) => return QueryResult::Error(*e),
        };
        let path = format!(
            "/apis/metrics.k8s.io/v1beta1/namespaces/{namespace}/pods/{}",
            pod.name
        );
        let request = match Request::new(path).get("", &GetParams::default()) {
            Ok(r) => r,
            Err(e) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target,
                    message: format!("the metrics request could not be built: {e}"),
                });
            }
        };
        match call(client.request_text(request)).await {
            Ok(body) => match parse_pod_metrics(&body, &pod) {
                Ok(usage) => value(usage),
                Err(message) => QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target,
                    message,
                }),
            },
            // A 404 is "no metrics server", as for nodes (the spec's words); a pod too new to
            // have a sample also answers 404, which the reason cannot tell apart (pending).
            Err(error) if error.status_code() == Some(404) => QueryResult::Unsupported {
                reason: NO_METRICS.to_owned(),
            },
            Err(error) => QueryResult::Error(error.to_query_error(&target)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;

    fn pod() -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            kind: ResourceKind::Pod,
            namespace: Some("checkout".to_owned()),
            name: "checkout-api-7d9f8c6b5-2xkqp".to_owned(),
        }
    }

    #[test]
    fn a_pods_usage_is_its_containers_summed_exactly() {
        // provenance: derived from the Kubernetes quantity grammar: 180m + 25m = 205 millicores;
        // 300Mi = 300 * 1048576 = 314572800 bytes, 22Mi = 23068672 bytes, sum 337641472 bytes
        // (322 MiB).
        let body = r#"{"kind":"PodMetrics","apiVersion":"metrics.k8s.io/v1beta1",
            "metadata":{"name":"checkout-api-7d9f8c6b5-2xkqp","namespace":"checkout"},
            "timestamp":"2026-12-01T14:06:30Z","window":"30s","containers":[
            {"name":"api","usage":{"cpu":"180m","memory":"300Mi"}},
            {"name":"mesh-proxy","usage":{"cpu":"25m","memory":"22Mi"}}]}"#;
        let usage = parse_pod_metrics(body, &pod()).expect("parses");
        assert_eq!(usage.cpu_millis, 205);
        assert_eq!(usage.memory_bytes, 337_641_472);
    }

    #[test]
    fn a_container_that_is_not_exact_fails_the_read_naming_it() {
        // provenance: rule A8: a quantity that is not exact is an error, not a rounded value.
        let body = r#"{"timestamp":"2026-12-01T14:06:30Z","containers":[
            {"name":"api","usage":{"cpu":"lots","memory":"1Mi"}}]}"#;
        let error = parse_pod_metrics(body, &pod()).expect_err("must fail");
        assert!(error.contains("api"), "{error}");
        assert!(parse_pod_metrics("{}", &pod()).is_err());
    }
}
