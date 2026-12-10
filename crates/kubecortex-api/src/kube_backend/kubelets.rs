//! The kubelet version of each node (Wave 39, IR-12), for the Upgrade check's skew part.
//! `status.nodeInfo.kubeletVersion` as written; a node whose kubelet has not reported has `None`,
//! never a guessed version (rule A1).

use super::kube_error::call;
use crate::backend::BoxFuture;
use kubecortex_core::{
    ContextId, NodeKubelet, QueryError, QueryErrorKind, QueryResult, ResultScope, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Node;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::ListParams;
use std::sync::Arc;

/// The reported kubelet version of a node, `None` when the kubelet has not posted `nodeInfo`.
pub(super) fn kubelet_of(node: &Node) -> Option<NodeKubelet> {
    let name = node.metadata.name.clone()?;
    let version = node
        .status
        .as_ref()
        .and_then(|s| s.node_info.as_ref())
        .map(|i| i.kubelet_version.clone())
        .filter(|v| !v.is_empty());
    Some(NodeKubelet {
        name,
        kubelet_version: version,
    })
}

/// Lists the nodes page by page.
pub(super) fn kubelet_versions(
    cache: Arc<ClientCache>,
    context: ContextId,
) -> BoxFuture<QueryResult<Vec<NodeKubelet>>> {
    Box::pin(async move {
        let target = Target {
            context: context.clone(),
            namespace: None,
            kind: "Node".to_owned(),
            name: None,
        };
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(message) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target,
                    message,
                });
            }
        };
        let api: Api<Node> = Api::all(client);
        let (mut rows, mut page) = (Vec::new(), ListParams::default().limit(500));
        loop {
            let found = match call(api.list(&page)).await {
                Ok(f) => f,
                Err(e) => return QueryResult::Error(e.to_query_error(&target)),
            };
            let next = found.metadata.continue_.clone().filter(|t| !t.is_empty());
            rows.extend(found.items.iter().filter_map(kubelet_of));
            match next {
                Some(t) => page = ListParams::default().limit(500).continue_token(&t),
                None => break,
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        super::reads::read_scoped(rows, ResultScope::Complete)
    })
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived`. `status.nodeInfo.kubeletVersion` is the kubelet's version in the
    //! Node API (<https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/node-v1/>,
    //! `NodeSystemInfo`); the node object is hand-written JSON.
    use super::kubelet_of;
    use kubecortex_kube::k8s_openapi::api::core::v1::Node;
    use kubecortex_kube::k8s_openapi::serde_json::json;

    fn node(value: serde_json::Value) -> Node {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_version_is_what_the_kubelet_reports() {
        let n = node(json!({"metadata": {"name": "n1"}, "status": {"nodeInfo": {
            "architecture": "amd64", "bootID": "b", "containerRuntimeVersion": "containerd://2.0.0",
            "kernelVersion": "6.1", "kubeProxyVersion": "v1.34.2", "kubeletVersion": "v1.31.6+k3s1",
            "machineID": "m", "operatingSystem": "linux", "osImage": "os", "systemUUID": "u"}}}));
        let k = kubelet_of(&n).unwrap();
        assert_eq!(k.name, "n1");
        assert_eq!(k.kubelet_version.as_deref(), Some("v1.31.6+k3s1"));
    }

    #[test]
    fn a_node_that_has_not_reported_has_no_version() {
        let n = node(json!({"metadata": {"name": "n2"}}));
        assert_eq!(kubelet_of(&n).unwrap().kubelet_version, None);
    }
}
