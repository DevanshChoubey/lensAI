//! Tool invoker filtering and curated SRE tool allowlist.
//!
//! Exposing all 120+ MCP tool schemas to an in-process agent consumes 15,000+ tokens
//! on every request before any user message is evaluated. `FilteredToolInvoker`
//! scopes the native agent's advertised tools to the curated `CORE_SRE_TOOLS` set,
//! preserving full diagnostic and remediation capabilities while reducing static
//! schema overhead by ~70%.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::error::LlmError;
use crate::provider::{ToolCallResult, ToolInvoker};
use crate::types::ToolDef;

/// Core 42 Kubernetes SRE tools essential for workload diagnosis, manifest inspection,
/// event timeline triage, node health, networking, safe remediation, and dynamic playbook retrieval.
pub const CORE_SRE_TOOLS: &[&str] = &[
    // Workloads & Pods
    "k8s.listPods",
    "k8s.listDeployments",
    "k8s.listStatefulSets",
    "k8s.listDaemonSets",
    "k8s.listJobs",
    "k8s.listCronJobs",
    "k8s.listReplicaSets",
    "k8s.podOverview",
    "k8s.podCount",
    "k8s.podsOnNode",
    "k8s.podsForSelector",
    // Manifests & Objects
    "k8s.getManifest",
    "k8s.getObject",
    "k8s.diffManifest",
    "k8s.getCustomResource",
    "k8s.listCustomResource",
    "k8s.listResource",
    // Diagnostics & Triage
    "k8s.listChanges",
    "k8s.podLogs",
    "k8s.listEvents",
    "k8s.nodeMetrics",
    "k8s.podMetrics",
    // Cluster & Topology
    "k8s.listNodes",
    "k8s.nodeCapacityOverview",
    "k8s.listNamespaces",
    "k8s.clusterInfo",
    "k8s.clusterFacts",
    "k8s.topologyGraph",
    // Networking & Storage
    "k8s.listServices",
    "k8s.listEndpoints",
    "k8s.listEndpointSlices",
    "k8s.listIngresses",
    "k8s.listConfigMaps",
    "k8s.listNetworkPolicies",
    "k8s.listPersistentVolumeClaims",
    "k8s.listStorageClasses",
    // Actions & Safe Mutations
    "k8s.rolloutRestart",
    "k8s.scale",
    "k8s.deletePod",
    "k8s.cordonNode",
    // Monitoring & Connectivity. No free PromQL here: see `NEVER_MODEL_FACING`.
    "ping",
    // Playbooks & Diagnostic Skills
    "skills.get",
];

/// Tools a model is never offered, whatever allowlist a caller passes (owner decision
/// 2026-12-01, `docs/plans/wave-16.md`): metrics are asked for by a named query from a closed
/// enum, never by PromQL a model wrote. `k8s.prometheusQuery` takes free PromQL, so
/// [`FilteredToolInvoker::new`] drops it (and its underscore alias) even when it is asked to allow it.
pub const NEVER_MODEL_FACING: &[&str] = &["k8s.prometheusQuery"];

/// A decorator that restricts `list_tools` to a permitted subset of tool names, and refuses
/// `call_tool` for any name outside it ([`LlmError::ToolNotAllowed`]) before the inner invoker is
/// reached.
pub struct FilteredToolInvoker<T> {
    inner: T,
    allowed: HashSet<String>,
}

impl<T> FilteredToolInvoker<T> {
    pub fn new(inner: T, allowed_names: &[&str]) -> Self {
        let mut allowed = HashSet::with_capacity(allowed_names.len() * 2);
        for &name in allowed_names {
            if NEVER_MODEL_FACING.contains(&name) {
                continue;
            }
            allowed.insert(name.to_string());
            // Support provider-safe underscore aliases (e.g. k8s_listPods)
            allowed.insert(name.replace('.', "_"));
        }
        Self { inner, allowed }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }
}

#[async_trait]
impl<T: ToolInvoker + ?Sized> ToolInvoker for Arc<T> {
    async fn list_tools(&self) -> Result<Vec<ToolDef>, LlmError> {
        (**self).list_tools().await
    }

    async fn call_tool(&self, name: &str, args: &Value) -> Result<ToolCallResult, LlmError> {
        (**self).call_tool(name, args).await
    }
}

#[async_trait]
impl<T: ToolInvoker> ToolInvoker for FilteredToolInvoker<T> {
    async fn list_tools(&self) -> Result<Vec<ToolDef>, LlmError> {
        let all = self.inner.list_tools().await?;
        Ok(all
            .into_iter()
            .filter(|t| self.allowed.contains(&t.name))
            .collect())
    }

    async fn call_tool(&self, name: &str, args: &Value) -> Result<ToolCallResult, LlmError> {
        if !self.allowed.contains(name) {
            return Err(LlmError::ToolNotAllowed {
                name: name.to_owned(),
            });
        }
        self.inner.call_tool(name, args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct StubInvoker {
        tools: Vec<ToolDef>,
    }

    #[async_trait]
    impl ToolInvoker for StubInvoker {
        async fn list_tools(&self) -> Result<Vec<ToolDef>, LlmError> {
            Ok(self.tools.clone())
        }

        async fn call_tool(&self, name: &str, args: &Value) -> Result<ToolCallResult, LlmError> {
            Ok(ToolCallResult {
                content: format!("called {name} with {args}"),
                is_error: false,
                denied: false,
            })
        }
    }

    fn stub_tool(name: &str) -> ToolDef {
        ToolDef {
            name: name.to_string(),
            description: format!("Description for {name}"),
            input_schema: json!({ "type": "object" }),
            read_only: true,
        }
    }

    #[tokio::test]
    async fn test_filtered_invoker_allows_dotted_and_underscored_names() {
        let stub = StubInvoker {
            tools: vec![
                stub_tool("k8s.listPods"),
                stub_tool("k8s_listDeployments"),
                stub_tool("unrelated.secretDump"),
                stub_tool("k8s.rolloutRestart"),
            ],
        };

        let filtered = FilteredToolInvoker::new(stub, CORE_SRE_TOOLS);
        let tools = filtered.list_tools().await.unwrap();

        let names: Vec<String> = tools.into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            vec!["k8s.listPods", "k8s_listDeployments", "k8s.rolloutRestart"]
        );
    }

    #[tokio::test]
    async fn test_filtered_invoker_delegates_call_tool() {
        let stub = StubInvoker { tools: vec![] };
        let filtered = FilteredToolInvoker::new(stub, CORE_SRE_TOOLS);
        let res = filtered
            .call_tool("k8s.listPods", &json!({ "namespace": "default" }))
            .await
            .unwrap();
        assert_eq!(
            res.content,
            "called k8s.listPods with {\"namespace\":\"default\"}"
        );
    }

    #[tokio::test]
    async fn test_arc_tool_invoker_delegates() {
        let stub = Arc::new(StubInvoker {
            tools: vec![stub_tool("k8s.listPods")],
        });
        let tools = stub.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
    }

    #[test]
    fn test_core_sre_tools_count_and_inclusions() {
        // 42, was 43: `k8s.prometheusQuery` (free PromQL) was removed by the owner decision of
        // 2026-12-01 (`docs/plans/wave-16.md`); no other entry changed.
        assert_eq!(CORE_SRE_TOOLS.len(), 42);
        assert!(CORE_SRE_TOOLS.contains(&"k8s.listResource"));
        assert!(CORE_SRE_TOOLS.contains(&"k8s.listCustomResource"));
        assert!(CORE_SRE_TOOLS.contains(&"k8s.listEndpoints"));
        assert!(CORE_SRE_TOOLS.contains(&"k8s.listEndpointSlices"));
        assert!(CORE_SRE_TOOLS.contains(&"k8s.podLogs"));
        assert!(CORE_SRE_TOOLS.contains(&"k8s.nodeCapacityOverview"));
        assert!(CORE_SRE_TOOLS.contains(&"skills.get"));
        assert!(!CORE_SRE_TOOLS.contains(&"skills.list"));
    }

    /// Wave 16: no model-facing allowlist carries free PromQL, by its dotted name or the
    /// provider-safe underscore alias.
    #[test]
    fn no_model_facing_allowlist_carries_free_promql() {
        for &forbidden in NEVER_MODEL_FACING {
            let alias = forbidden.replace('.', "_");
            assert!(!CORE_SRE_TOOLS.contains(&forbidden), "{forbidden}");
            assert!(!CORE_SRE_TOOLS.contains(&alias.as_str()), "{alias}");
        }
        // Nothing on the list is a PromQL tool under another name either.
        for name in CORE_SRE_TOOLS {
            let lower = name.to_ascii_lowercase();
            assert!(
                !lower.contains("prometheus") && !lower.contains("promql"),
                "{name}"
            );
        }
    }

    /// Asking a filter to allow free PromQL does not allow it: the tool is never listed.
    #[tokio::test]
    async fn free_promql_cannot_be_allowed() {
        let stub = StubInvoker {
            tools: vec![
                stub_tool("k8s.prometheusQuery"),
                stub_tool("k8s_prometheusQuery"),
                stub_tool("k8s.listPods"),
            ],
        };
        let filtered = FilteredToolInvoker::new(stub, &["k8s.prometheusQuery", "k8s.listPods"]);
        let names: Vec<String> = filtered
            .list_tools()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, vec!["k8s.listPods"]);
    }

    #[tokio::test]
    async fn a_call_to_a_tool_off_the_allowlist_is_refused() {
        // The fence holds at dispatch too: a model that names a tool it was never offered gets a
        // typed refusal, and the inner invoker is never reached.
        let stub = StubInvoker { tools: vec![] };
        let filtered = FilteredToolInvoker::new(stub, CORE_SRE_TOOLS);
        let refused = filtered
            .call_tool("unrelated.secretDump", &json!({}))
            .await
            .unwrap_err();
        assert!(
            matches!(&refused, LlmError::ToolNotAllowed { name } if name == "unrelated.secretDump"),
            "{refused:?}"
        );
        // The underscore alias of an allowed tool still dispatches.
        let alias = filtered
            .call_tool("k8s_listPods", &json!({}))
            .await
            .unwrap();
        assert_eq!(alias.content, "called k8s_listPods with {}");
    }

    #[tokio::test]
    async fn free_promql_is_refused_at_dispatch_even_when_asked_for() {
        let stub = StubInvoker { tools: vec![] };
        let filtered = FilteredToolInvoker::new(stub, &["k8s.prometheusQuery", "k8s.listPods"]);
        for name in ["k8s.prometheusQuery", "k8s_prometheusQuery"] {
            let refused = filtered
                .call_tool(name, &json!({ "query": "up" }))
                .await
                .unwrap_err();
            assert!(
                matches!(&refused, LlmError::ToolNotAllowed { name: n } if n == name),
                "{refused:?}"
            );
        }
    }
}
