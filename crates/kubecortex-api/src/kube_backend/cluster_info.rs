//! Node usage from `metrics.k8s.io` and the API server's version (rules A1, A2, A8).

use super::classify::query_error;
use super::convert::parse_time;
use super::kube_error::{CallError, call};
use super::reads::read_value;
use crate::backend::BoxFuture;
use kubecortex_core::{ContextId, NodeUsage, QueryError, QueryErrorKind, QueryResult, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::Request;
use serde::Deserialize;
use std::sync::Arc;

/// The reason a cluster without a metrics server reports (the spec's exact words).
pub(super) const NO_METRICS: &str = "no metrics server";

const NODES_PATH: &str = "/apis/metrics.k8s.io/v1beta1/nodes";

#[derive(Deserialize)]
struct NodeMetricsList {
    items: Vec<NodeMetrics>,
}

#[derive(Deserialize)]
struct NodeMetrics {
    metadata: Named,
    timestamp: String,
    usage: Usage,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Usage {
    cpu: String,
    memory: String,
}

/// The usage of every node in a `NodeMetricsList` body, sorted by node name (rule A7). A node
/// whose quantity or time is not exact fails the whole read naming the node: a skipped node
/// would read as a node with no usage.
pub(super) fn parse_node_metrics(body: &str) -> Result<Vec<NodeUsage>, String> {
    let list: NodeMetricsList = serde_json::from_str(body)
        .map_err(|e| format!("the metrics answer is not a NodeMetricsList: {e}"))?;
    let mut usages = Vec::with_capacity(list.items.len());
    for item in &list.items {
        let node = &item.metadata.name;
        let at = parse_time(&item.timestamp).ok_or_else(|| {
            format!(
                "node {node}: timestamp {:?} is not RFC 3339",
                item.timestamp
            )
        })?;
        let usage = NodeUsage::parse(node, &item.usage.cpu, &item.usage.memory, at)
            .map_err(|e| format!("node {node}: {e}"))?;
        usages.push(usage);
    }
    usages.sort_by(|a, b| a.node.cmp(&b.node));
    Ok(usages)
}

fn metrics_target(context: &ContextId) -> Target {
    Target {
        context: context.clone(),
        namespace: None,
        kind: "NodeMetrics".to_owned(),
        name: None,
    }
}

/// How a failed metrics read is reported: 404 is "no metrics server" (the aggregated API is not
/// served), never zero usage. Anything else, including a 503 from a registered but unhealthy
/// metrics server, is an error naming what the server said.
pub(super) fn metrics_failure(error: &CallError, target: &Target) -> QueryResult<Vec<NodeUsage>> {
    if error.status_code() == Some(404) {
        return QueryResult::Unsupported {
            reason: NO_METRICS.to_owned(),
        };
    }
    QueryResult::Error(error.to_query_error(target))
}

/// Reads node usage from `metrics.k8s.io`.
pub(super) fn node_metrics(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<Vec<NodeUsage>>> {
    let context = context.clone();
    Box::pin(async move {
        let target = metrics_target(&context);
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let request = match Request::new(NODES_PATH).list(&ListParams::default()) {
            Ok(request) => request,
            Err(e) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target,
                    message: format!("the metrics request could not be built: {e}"),
                });
            }
        };
        match call(client.request_text(request)).await {
            Ok(body) => match parse_node_metrics(&body) {
                Ok(usages) => read_value(usages),
                Err(message) => QueryResult::Error(QueryError {
                    kind: QueryErrorKind::Other,
                    target,
                    message,
                }),
            },
            Err(error) => metrics_failure(&error, &target),
        }
    })
}

/// Reads the API server's version, for example `v1.34.2`.
pub(super) fn server_version(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<String>> {
    let context = context.clone();
    Box::pin(async move {
        let target = Target {
            context: context.clone(),
            namespace: None,
            kind: "Version".to_owned(),
            name: None,
        };
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        match call(client.apiserver_version()).await {
            Ok(info) => read_value(info.git_version),
            Err(error) => QueryResult::Error(error.to_query_error(&target)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::QueryErrorKind;
    use kubecortex_kube::kube;
    use kubecortex_kube::kube::core::Status;

    fn api_error(code: u16) -> CallError {
        CallError::Kube(kube::Error::Api(Box::new(
            Status::failure("fictional message", "Reason").with_code(code),
        )))
    }

    fn target() -> Target {
        metrics_target(&ContextId("ctx-a".to_owned()))
    }

    #[test]
    fn a_cluster_without_a_metrics_server_is_unsupported_never_zero() {
        // provenance: the spec: 404 on metrics.k8s.io means the aggregated API is not served;
        // the reason text is the spec's "no metrics server".
        let result = metrics_failure(&api_error(404), &target());
        assert_eq!(
            result,
            QueryResult::Unsupported {
                reason: "no metrics server".to_owned()
            }
        );
    }

    #[test]
    fn other_failures_are_errors_with_their_kind() {
        // provenance: API conventions: 403 is RBAC, 503 is a registered but unavailable
        // aggregated API: neither is "no metrics server" and neither is zero usage.
        let QueryResult::Error(forbidden) = metrics_failure(&api_error(403), &target()) else {
            panic!("a 403 is an error");
        };
        assert_eq!(forbidden.kind, QueryErrorKind::Forbidden);
        let QueryResult::Error(down) = metrics_failure(&api_error(503), &target()) else {
            panic!("a 503 is an error");
        };
        assert_eq!(down.kind, QueryErrorKind::Other);
    }

    const LIST: &str = r#"{"kind":"NodeMetricsList","apiVersion":"metrics.k8s.io/v1beta1","items":[
        {"metadata":{"name":"node-b"},"timestamp":"2026-11-01T10:00:00Z","window":"30s",
         "usage":{"cpu":"250m","memory":"1Gi"}},
        {"metadata":{"name":"node-a"},"timestamp":"2026-11-01T10:00:00Z","window":"30s",
         "usage":{"cpu":"1500000n","memory":"2048Ki"}}]}"#;

    #[test]
    fn node_metrics_are_parsed_exactly_and_sorted_by_node() {
        // provenance: derived from the Kubernetes quantity grammar: 250m is 250 millicores; 1Gi
        // is 2^30 = 1073741824 bytes; 1500000n is 1500000 nanocores = 1.5 millicores, which does
        // not fit whole millicores; 2048Ki is 2048 * 1024 = 2097152 bytes.
        let usages = parse_node_metrics(LIST).expect("parses");
        let nodes: Vec<&str> = usages.iter().map(|u| u.node.as_str()).collect();
        assert_eq!(nodes, ["node-a", "node-b"]);
        let b = usages.iter().find(|u| u.node == "node-b").expect("node-b");
        assert_eq!(b.cpu_millis, 250);
        assert_eq!(b.memory_bytes, 1_073_741_824);
    }

    #[test]
    fn a_bad_quantity_fails_the_read_and_names_the_node() {
        // provenance: rule A8: a quantity that is not exact is an error, not a rounded value.
        let body = r#"{"items":[{"metadata":{"name":"node-z"},"timestamp":"2026-11-01T10:00:00Z",
            "usage":{"cpu":"lots","memory":"1Gi"}}]}"#;
        let error = parse_node_metrics(body).expect_err("must fail");
        assert!(error.contains("node-z"), "{error}");
    }

    #[test]
    fn an_answer_that_is_not_a_node_metrics_list_is_an_error() {
        assert!(parse_node_metrics("{}").is_err());
        assert!(parse_node_metrics("not json").is_err());
    }
}
