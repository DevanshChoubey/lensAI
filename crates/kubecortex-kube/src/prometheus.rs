//! `k8s.prometheusDiscover`, and Rust calls for instant and range queries —
//! reading a metrics backend the cluster already runs, without installing
//! anything. No registered capability takes free PromQL (Wave 16, owner
//! decision 2026-12-01): metrics reach callers through `kubecortex-api`'s named
//! queries.
//!
//! ## Why this exists
//!
//! [`crate::topology`] can say what a workload was BUILT to talk to, from its
//! configuration. It cannot say what actually happened: no request rate, no
//! error rate, no latency. Those live in a time series, and the only ones a
//! cluster is likely to already have are a Prometheus and whatever is feeding
//! it — Istio's `istio_requests_total`, Linkerd's `response_total`, Cilium
//! Hubble's flows, or an application's own RED metrics. One query path reaches
//! all of them, which is why this is a general capability and not a topology
//! detail: the Control Room's tiles need exactly the same thing.
//!
//! Nothing here installs a mesh or an agent. If the cluster has no Prometheus,
//! discovery returns nothing and every caller carries on without observed data.
//!
//! ## Reached through the API server, not a port-forward
//!
//! A Prometheus Service is a ClusterIP: KubeCortex cannot dial it from the
//! machine. The obvious answer is a port-forward, and it is the wrong one — it
//! is a long-lived tunnel, a local port to allocate and free, and a lifetime to
//! manage for what should be one request.
//!
//! The API server already proxies to Services:
//!
//! ```text
//! /api/v1/namespaces/<ns>/services/<name>:<port>/proxy/api/v1/query?query=...
//! ```
//!
//! That runs over the connection and the credentials KubeCortex already has, so it
//! works wherever `kubectl` works — including through a bastion, an OIDC login
//! or an exec plugin — and needs no new permission beyond `services/proxy`.
//! Nothing is left running afterwards.
//!
//! ## Discovery is deliberately suspicious
//!
//! Half the Services with `prometheus` in the name do not serve the query API:
//! `prometheus-operator` is a controller, `prometheus-node-exporter` and
//! `prometheus-kube-state-metrics` are exporters that are scraped BY
//! Prometheus, `alertmanager` and `pushgateway` are neither. Querying one of
//! those returns a 404 that looks like an outage rather than a mistake, so the
//! exclusions are as much of this module as the matches.

use std::sync::Arc;

use k8s_openapi::api::core::v1::Service;
use kube::api::ListParams;
use kube::Api;
use kubecortex_capability::{Annotations, Capability, CapabilityError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::client_cache::ClientCache;

mod parse;
mod transport;

pub use parse::{
    parse_instant, parse_range, Decimal, InstantAnswer, Point, RangeAnswer, Sample, Series,
    SkipReason, Skipped,
};
pub use transport::{
    classify_raw, classify_response, encode_query, escape_label_value, get_forwarded,
    get_proxied_bytes, instant_query_path, instant_query_suffix, proxied_path, quote_meta,
    range_query_path, range_query_suffix, PrometheusError, ProxyFailure, RangeError, RangeRequest,
    BODY_LIMIT, BUILDINFO_PATH, MAX_POINTS, MAX_RANGE_SECONDS, MIN_RANGE_SECONDS, MIN_STEP_SECONDS,
    QUERY_TIMEOUT,
};

/// What is answering, when it can be told apart.
///
/// Only ever a hint for the caller's choice of query — every one of these
/// serves the Prometheus query API, which is the whole reason one path reaches
/// them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Flavour {
    Prometheus,
    Thanos,
    Mimir,
    VictoriaMetrics,
}

/// Where a query API is, in exactly the shape that addresses one.
///
/// The field is `service` and not `name` deliberately: a candidate IS a
/// [`crate::topology::PrometheusSource`] plus a flavour, so whatever discovery
/// returns can be handed straight to a query.
///
/// It was `name` once. The screen passed a candidate through unchanged and
/// every graph came back `invalid input: missing field "service"` — a mismatch
/// the compiler could not see across the IPC boundary, and which the screen's
/// own test could not either, because the fixture was written from the same
/// wrong assumption as the code. Making the two shapes compose is what stops
/// that, rather than a mapping step someone has to remember.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct PrometheusCandidate {
    pub namespace: String,
    pub service: String,
    pub port: i32,
    pub flavour: Flavour,
}

/// Service names that contain a match word but do not serve the query API.
///
/// Every one of these is a real thing found beside a Prometheus: exporters it
/// scrapes, the controller that deploys it, parts of the alerting path, and the
/// Grafana that charts it (named after the same release, so its name says
/// "prometheus"). Pointing a query at any of them fails in a way that reads like the
/// cluster is broken rather than like the wrong address.
const NOT_A_QUERY_API: &[&str] = &[
    "operator",
    "node-exporter",
    "kube-state-metrics",
    "alertmanager",
    "pushgateway",
    "adapter",
    "config-reloader",
    "blackbox",
    "snmp",
    "grafana",
];

/// Ports a query API is served on, best first.
const QUERY_PORTS: &[i32] = &[9090, 10902, 8481, 8428, 9009];

fn flavour_of(name: &str) -> Option<Flavour> {
    if name.contains("thanos") {
        // Only the query layer answers PromQL; a sidecar, compactor or store
        // gateway does not.
        return name.contains("query").then_some(Flavour::Thanos);
    }
    if name.contains("victoria") || name.starts_with("vmselect") || name.starts_with("vmsingle") {
        return Some(Flavour::VictoriaMetrics);
    }
    if name.contains("mimir") {
        return name.contains("query").then_some(Flavour::Mimir);
    }
    name.contains("prometheus").then_some(Flavour::Prometheus)
}

/// The port to ask on: a named one first, since a chart that renames its port
/// is likelier to have moved it than to have kept 9090.
fn query_port(service: &Service) -> Option<i32> {
    let ports = service.spec.as_ref()?.ports.as_ref()?;
    let named = ports.iter().find(|p| {
        p.name
            .as_deref()
            .is_some_and(|n| n == "web" || n == "http-web" || n == "http" || n == "query")
    });
    if let Some(port) = named {
        return Some(port.port);
    }
    ports
        .iter()
        .find(|p| QUERY_PORTS.contains(&p.port))
        .map(|p| p.port)
}

/// Every Service that looks like it serves the Prometheus query API.
///
/// Matched on the well-known label first — a chart that sets
/// `app.kubernetes.io/name` is telling us outright — and on the name only as a
/// fallback, always minus `NOT_A_QUERY_API`.
pub fn candidates(services: &[Service]) -> Vec<PrometheusCandidate> {
    let mut out: Vec<PrometheusCandidate> = Vec::new();
    for service in services {
        let name = service.metadata.name.clone().unwrap_or_default();
        let labelled = service
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get("app.kubernetes.io/name"))
            .cloned()
            .unwrap_or_default();
        // The label names the component; the Service name is the release plus
        // the component, so both are tested against the same exclusions.
        let subject = if labelled.is_empty() {
            name.clone()
        } else {
            labelled
        };
        if NOT_A_QUERY_API
            .iter()
            .any(|bad| name.contains(bad) || subject.contains(bad))
        {
            continue;
        }
        let Some(flavour) = flavour_of(&subject).or_else(|| flavour_of(&name)) else {
            continue;
        };
        let Some(port) = query_port(service) else {
            continue;
        };
        out.push(PrometheusCandidate {
            namespace: service.metadata.namespace.clone().unwrap_or_default(),
            service: name,
            port,
            flavour,
        });
    }
    out.sort_by(|a, b| {
        a.namespace
            .cmp(&b.namespace)
            .then(a.service.cmp(&b.service))
    });
    out
}

/// Every Service in the cluster that looks like a Prometheus query API.
///
/// A list that is forbidden or fails is an error ([`PrometheusError::ServiceListForbidden`],
/// [`PrometheusError::ServiceListFailed`]), never an empty answer: "none found" is only said when
/// the list was read (rule A1).
pub async fn discover(client: &kube::Client) -> Result<Vec<PrometheusCandidate>, PrometheusError> {
    // Every namespace: a monitoring stack is rarely in the one a reader happens to be looking at.
    let api: Api<Service> = Api::all(client.clone());
    let list = tokio::time::timeout(QUERY_TIMEOUT, api.list(&ListParams::default()))
        .await
        .map_err(|_| PrometheusError::ServiceListFailed("listing Services timed out".into()))?
        .map_err(|e| match &e {
            kube::Error::Api(status) if status.code == 403 => {
                PrometheusError::ServiceListForbidden(status.message.clone())
            }
            _ => PrometheusError::ServiceListFailed(e.to_string()),
        })?;
    Ok(candidates(&list.items))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DiscoverIn {
    pub context: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DiscoverOut {
    /// Every Service that looks like a query API. Empty is an ordinary answer (most
    /// clusters do not run one); a list that could not be read is an error instead.
    pub candidates: Vec<PrometheusCandidate>,
}

/// `k8s.prometheusDiscover` — find a metrics backend the cluster already runs.
pub fn prometheus_discover_capability(cache: Arc<ClientCache>) -> Capability {
    Capability::typed::<DiscoverIn, DiscoverOut, _, _>(
        "k8s.prometheusDiscover",
        "find a Prometheus-compatible query API running in the cluster",
        Annotations::READ_ONLY,
        move |input: DiscoverIn| {
            let cache = cache.clone();
            async move {
                let client = cache
                    .get(&input.context)
                    .await
                    .map_err(CapabilityError::Handler)?;
                let found = discover(&client)
                    .await
                    .map_err(|e| CapabilityError::Handler(e.to_string()))?;
                Ok(DiscoverOut { candidates: found })
            }
        },
    )
}

/// One instant query, for a caller that already holds a client.
///
/// An internal Rust call, not a registered capability: [`crate::topology`]
/// calls it with its own fixed queries, and nothing takes PromQL from a model
/// or a registry caller.
pub async fn instant_query(
    client: &kube::Client,
    namespace: &str,
    service: &str,
    port: i32,
    query: &str,
) -> Result<InstantAnswer, PrometheusError> {
    let path = instant_query_path(namespace, service, port, query);
    parse_instant(&transport::get_proxied(client, &path).await?)
}

/// One range query through the service proxy, inside the limits [`RangeRequest`] checks, with a
/// 4 MiB body and a 10 s timeout. Every series is returned; the caller picks which to draw.
pub async fn range_query(
    client: &kube::Client,
    namespace: &str,
    service: &str,
    port: i32,
    query: &str,
    range: &RangeRequest,
) -> Result<RangeAnswer, PrometheusError> {
    let path = range_query_path(namespace, service, port, query, range);
    parse_range(&transport::get_proxied(client, &path).await?)
}

/// How one request reaches an in-cluster Prometheus (Wave 16 phase 1).
#[derive(Clone, Copy)]
pub enum Via<'a> {
    /// The API server's service proxy to `service:port` in `namespace`.
    Proxy {
        /// The context's client.
        client: &'a kube::Client,
        /// The Service's namespace.
        namespace: &'a str,
        /// The Service.
        service: &'a str,
        /// The Service port.
        port: i32,
    },
    /// A port-forward to `port` of `pod` (a ready pod behind the Service, picked by the caller).
    Forward {
        /// Pods in the Service's namespace.
        pods: &'a Api<k8s_openapi::api::core::v1::Pod>,
        /// The pod.
        pod: &'a str,
        /// The pod's port.
        port: u16,
    },
}

/// GET `suffix` (a path as Prometheus serves it) the way `via` says, with the body cap and the
/// timeout, and classify the answer.
pub async fn fetch(via: Via<'_>, suffix: &str) -> Result<serde_json::Value, PrometheusError> {
    match via {
        Via::Proxy {
            client,
            namespace,
            service,
            port,
        } => transport::get_proxied(client, &proxied_path(namespace, service, port, suffix)).await,
        Via::Forward { pods, pod, port } => get_forwarded(pods, pod, port, suffix).await,
    }
}

/// What `/api/v1/status/buildinfo` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    /// `data.version`, when present and text.
    pub version: Option<String>,
}

/// Read a buildinfo answer: a Prometheus envelope with `status: "success"`. An error envelope is
/// [`PrometheusError::Query`]; JSON without the envelope is [`PrometheusError::NotPrometheus`].
pub fn parse_buildinfo(body: &serde_json::Value) -> Result<BuildInfo, PrometheusError> {
    use serde_json::Value;
    match body.get("status").and_then(Value::as_str) {
        Some("success") => Ok(BuildInfo {
            version: body
                .get("data")
                .and_then(|d| d.get("version"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        Some("error") => Err(PrometheusError::Query {
            error_type: body
                .get("errorType")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            error: body
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        _ => Err(PrometheusError::NotPrometheus),
    }
}

/// Ask `via` for its build information: whether something that speaks the Prometheus API
/// answers, and its version.
pub async fn build_info(via: Via<'_>) -> Result<BuildInfo, PrometheusError> {
    parse_buildinfo(&fetch(via, BUILDINFO_PATH).await?)
}

/// One instant query the way `via` says.
pub async fn instant(via: Via<'_>, query: &str) -> Result<InstantAnswer, PrometheusError> {
    parse_instant(&fetch(via, &instant_query_suffix(query)).await?)
}

/// One range query the way `via` says, inside the limits [`RangeRequest`] checks.
pub async fn range(
    via: Via<'_>,
    query: &str,
    range: &RangeRequest,
) -> Result<RangeAnswer, PrometheusError> {
    parse_range(&fetch(via, &range_query_suffix(query, range)).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::api::core::v1::{ServicePort, ServiceSpec};
    use kube::core::ObjectMeta;
    use serde_json::json;
    use std::path::PathBuf;

    fn service(
        namespace: &str,
        name: &str,
        labels: &[(&str, &str)],
        ports: &[(&str, i32)],
    ) -> Service {
        Service {
            metadata: ObjectMeta {
                name: Some(name.into()),
                namespace: Some(namespace.into()),
                labels: if labels.is_empty() {
                    None
                } else {
                    Some(
                        labels
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect(),
                    )
                },
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                ports: Some(
                    ports
                        .iter()
                        .map(|(name, port)| ServicePort {
                            name: (!name.is_empty()).then(|| (*name).to_string()),
                            port: *port,
                            ..Default::default()
                        })
                        .collect(),
                ),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn capabilities_have_expected_ids() {
        let cache = ClientCache::new(PathBuf::from("/x"));
        let discover = prometheus_discover_capability(cache);
        assert_eq!(discover.id, "k8s.prometheusDiscover");
        assert!(discover.annotations.read_only);
    }

    #[test]
    fn what_discovery_returns_is_what_a_query_accepts() {
        // The bug this pins: a candidate carried `name` while the query input
        // wanted `service`, so the screen passing one straight to the other got
        // `invalid input: missing field "service"` on every graph. Neither the
        // compiler nor a mocked screen test could see it — the two sides only
        // meet as JSON, across an IPC boundary.
        //
        // Serialised and then deserialised as the other type, which is exactly
        // the trip the value makes.
        let found = candidates(&[service(
            "monitoring",
            "prometheus",
            &[("app.kubernetes.io/name", "prometheus")],
            &[("web", 9090)],
        )]);
        let json = serde_json::to_value(&found[0]).unwrap();
        let source: crate::topology::PrometheusSource =
            serde_json::from_value(json).expect("a candidate must address a query");
        assert_eq!(source.namespace, "monitoring");
        assert_eq!(source.service, "prometheus");
        assert_eq!(source.port, 9090);
    }

    #[test]
    fn finds_a_prometheus_by_its_well_known_label() {
        let found = candidates(&[service(
            "monitoring",
            "kube-prometheus-stack-prometheus",
            &[("app.kubernetes.io/name", "prometheus")],
            &[("http-web", 9090)],
        )]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].namespace, "monitoring");
        assert_eq!(found[0].port, 9090);
        assert_eq!(found[0].flavour, Flavour::Prometheus);
    }

    #[test]
    fn refuses_the_things_that_sit_beside_a_prometheus() {
        // Every one of these is real and none serves the query API. Pointing a
        // query at one fails in a way that reads like an outage rather than
        // like the wrong address.
        let found = candidates(&[
            service("monitoring", "prometheus-operator", &[], &[("http", 8080)]),
            service(
                "monitoring",
                "prometheus-node-exporter",
                &[],
                &[("metrics", 9100)],
            ),
            service(
                "monitoring",
                "prometheus-kube-state-metrics",
                &[],
                &[("http", 8080)],
            ),
            service("monitoring", "alertmanager-operated", &[], &[("web", 9093)]),
            service(
                "monitoring",
                "prometheus-pushgateway",
                &[],
                &[("http", 9091)],
            ),
            service("monitoring", "prometheus-adapter", &[], &[("https", 443)]),
        ]);
        assert_eq!(found, vec![], "none of these answers PromQL");
    }

    #[test]
    fn a_labelled_grafana_named_after_a_prometheus_release_is_refused() {
        // kube-prometheus-stack names every Service after its release, so its Grafana is
        // "<release>-grafana" and carries "prometheus" in the name. Its label says `grafana`, but
        // the name fallback (kept for a Thanos labelled only `thanos`) still matched it, and
        // port 80 was offered as a Prometheus.
        let found = candidates(&[
            service(
                "monitoring",
                "kube-prometheus-grafana",
                &[("app.kubernetes.io/name", "grafana")],
                &[("http-web", 80)],
            ),
            service(
                "monitoring",
                "kube-prometheus-kube-prome-prometheus",
                &[("app.kubernetes.io/name", "prometheus")],
                &[("http-web", 9090)],
            ),
        ]);
        assert_eq!(
            found.iter().map(|c| c.service.as_str()).collect::<Vec<_>>(),
            vec!["kube-prometheus-kube-prome-prometheus"],
        );
    }

    #[test]
    fn an_unlabelled_grafana_named_after_a_prometheus_release_is_refused() {
        // The same Grafana without the label: its name still says what it is.
        assert_eq!(
            candidates(&[service(
                "monitoring",
                "prometheus-stack-grafana",
                &[],
                &[("http", 80)],
            )]),
            vec![]
        );
    }

    #[test]
    fn only_the_query_layer_of_a_thanos_or_mimir_counts() {
        // A sidecar, a compactor and a store gateway all carry the name and
        // none of them answers a query.
        let found = candidates(&[
            service("monitoring", "thanos-query", &[], &[("http", 10902)]),
            service("monitoring", "thanos-store", &[], &[("http", 10902)]),
            service("monitoring", "thanos-compactor", &[], &[("http", 10902)]),
            service("monitoring", "mimir-query-frontend", &[], &[("http", 8080)]),
            service("monitoring", "mimir-ingester", &[], &[("http", 8080)]),
        ]);
        assert_eq!(
            found.iter().map(|c| c.service.as_str()).collect::<Vec<_>>(),
            vec!["mimir-query-frontend", "thanos-query"],
        );
    }

    #[test]
    fn prefers_a_named_port_over_a_well_known_number() {
        // A chart that renamed its port is likelier to have moved it than to
        // have kept 9090 beside it.
        let found = candidates(&[service(
            "monitoring",
            "prometheus",
            &[],
            &[("metrics", 9090), ("web", 9999)],
        )]);
        assert_eq!(found[0].port, 9999);
    }

    #[test]
    fn a_prometheus_on_no_recognisable_port_is_not_offered() {
        // Better nothing than a guess: a wrong port fails as a timeout, which
        // is the least legible failure there is.
        assert_eq!(
            candidates(&[service("m", "prometheus", &[], &[("", 1234)])]),
            vec![]
        );
    }

    #[test]
    fn a_query_is_encoded_so_a_selector_survives_the_round_trip() {
        // `+` is the one that bites: a decoder reads it as a space, so a
        // `[5m]` rate with a `+` anywhere in it comes back as a different
        // query. The braces and quotes of a selector matter just as much.
        let encoded = encode_query("sum(rate(istio_requests_total{code=~\"5..\"}[5m]))");
        assert!(!encoded.contains('+'));
        assert!(!encoded.contains('{'));
        assert!(!encoded.contains('"'));
        assert_eq!(encode_query("a b"), "a%20b");
        assert_eq!(encode_query("up"), "up");
    }

    #[test]
    fn the_path_proxies_through_the_api_server() {
        // Not a port-forward: this runs on the connection and credentials
        // KubeCortex already has, and leaves nothing behind.
        let path = instant_query_path("monitoring", "prometheus", 9090, "up");
        assert_eq!(
            path,
            "/api/v1/namespaces/monitoring/services/prometheus:9090/proxy/api/v1/query?query=up"
        );
    }

    #[test]
    fn reads_labels_and_values_out_of_a_result() {
        let body = json!({
            "status": "success",
            "data": {
                "resultType": "vector",
                "result": [{
                    "metric": { "source_workload": "checkout", "destination_service_name": "payments" },
                    "value": [1710000000.0, "41.2"]
                }]
            }
        });
        let series = parse_instant(&body).unwrap().samples;
        assert_eq!(series.len(), 1);
        // The value is kept as Prometheus wrote it ("41.2"), never through a float (rule A8).
        assert_eq!(series[0].value.as_str(), "41.2");
        assert_eq!(series[0].labels["source_workload"], "checkout");
    }

    #[test]
    fn a_failed_query_is_an_error_and_not_an_empty_result() {
        // Prometheus reports its own failures in a 200 body. Reading one as an
        // empty vector would tell a topology screen there is no traffic, which
        // is a confident false statement rather than a missing answer.
        let body = json!({ "status": "error", "errorType": "bad_data", "error": "parse error" });
        let err = parse_instant(&body).unwrap_err().to_string();
        assert!(err.contains("bad_data"), "{err}");
        assert!(err.contains("parse error"), "{err}");
        assert!(parse_instant(&json!({ "hello": "world" })).is_err());
    }

    #[test]
    fn values_that_are_not_finite_are_dropped_rather_than_defaulted() {
        // `NaN` and `+Inf` are legal in a result and neither is a rate worth
        // drawing; zero would be a number the cluster never reported.
        let body = json!({
            "status": "success",
            "data": { "result": [
                { "metric": {}, "value": [1.0, "NaN"] },
                { "metric": {}, "value": [1.0, "+Inf"] },
                { "metric": {}, "value": [1.0, "not-a-number"] },
                { "metric": {}, "value": [1.0, "7"] }
            ]}
        });
        let answer = parse_instant(&body).unwrap();
        let series = &answer.samples;
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].value.as_str(), "7");
        // Dropped from the samples, and no longer silently (rule A1): the three are listed and
        // the answer says it is partial.
        assert_eq!(answer.skipped.len(), 3);
        assert!(answer.is_partial());
    }
}

#[cfg(test)]
mod tests_parse;

#[cfg(test)]
mod tests_transport;

#[cfg(test)]
mod tests_via;
