//! What the pods of a namespace use, from `metrics.k8s.io`.

use super::super::classify::query_error;
use super::super::cluster_info::NO_METRICS;
use super::super::kube_error::call;
use super::super::prometheus::parse_pod_metrics;
use super::super::reads::read_value;
use crate::backend::BoxFuture;
use crate::pods_usage::namespace_of;
use kubecortex_core::{
    ContextId, ObjectRef, PodUsage, QueryError, QueryErrorKind, QueryResult, ReadScope,
    ResourceKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::Request;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
struct List {
    items: Vec<Value>,
}

/// The use of every pod in a `PodMetricsList`. One that cannot be read exactly fails the whole
/// read, naming it, as for nodes: left out, it would look like a pod that is not sampled yet.
pub(super) fn parse_list(body: &str, context: &ContextId) -> Result<Vec<PodUsage>, String> {
    let list: List = serde_json::from_str(body)
        .map_err(|e| format!("the metrics answer is not a PodMetricsList: {e}"))?;
    let read = |item: &Value| {
        let text = |at: &str| item.pointer(at).and_then(Value::as_str).map(str::to_owned);
        let name = text("/metadata/name").ok_or_else(|| "a pod has no name".to_owned())?;
        let pod = ObjectRef {
            context: context.clone(),
            namespace: text("/metadata/namespace"),
            kind: ResourceKind::Pod,
            name,
        };
        parse_pod_metrics(&item.to_string(), &pod).map_err(|e| format!("pod {}: {e}", pod.name))
    };
    list.items.iter().map(read).collect()
}

pub(in super::super) fn pods_usage(
    cache: Arc<ClientCache>,
    context: &ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<PodUsage>>> {
    let context = context.clone();
    Box::pin(async move {
        let path = match &scope {
            ReadScope::All => "/apis/metrics.k8s.io/v1beta1/pods".to_owned(),
            ReadScope::One(ns) => format!("/apis/metrics.k8s.io/v1beta1/namespaces/{ns}/pods"),
        };
        let target = Target {
            context: context.clone(),
            namespace: namespace_of(&scope).map(str::to_owned),
            kind: "PodMetrics".to_owned(),
            name: None,
        };
        let failed = |message: String| {
            QueryResult::Error(QueryError {
                kind: QueryErrorKind::Other,
                target: target.clone(),
                message,
            })
        };
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let request = match Request::new(path).list(&ListParams::default()) {
            Ok(request) => request,
            Err(e) => return failed(format!("the metrics request could not be built: {e}")),
        };
        match call(client.request_text(request)).await {
            Ok(body) => parse_list(&body, &context).map_or_else(failed, read_value),
            Err(error) if error.status_code() == Some(404) => QueryResult::Unsupported {
                reason: NO_METRICS.to_owned(),
            },
            Err(error) => QueryResult::Error(error.to_query_error(&target)),
        }
    })
}
