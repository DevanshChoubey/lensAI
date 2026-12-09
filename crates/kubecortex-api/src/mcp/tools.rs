//! The MCP server's tools: a closed set (rule A3) of reads, proposals and one status poll.
//! Nothing here writes to a cluster, reveals a value or runs a command (rules A4, A10, D7): a
//! proposal tool only records a request the user then reviews in the app.

use crate::reads::ReadTool;
use serde_json::{Map, Value, json};

/// Reads beyond the assistant's thirteen, each through the backend read a screen makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MoreRead {
    ListKind,
    KindDetail,
    Yaml,
    NodeMetrics,
    ServerVersion,
    ApiResources,
    HelmRelease,
    ArgoApps,
    ArgoAppSets,
    ArgoProjects,
    ArgoApp,
    FluxList,
    FluxObject,
    Rollouts,
    Rollout,
    GatewayKinds,
    GatewayList,
    GatewayObject,
    ServiceRoutes,
    AdmissionKinds,
    AdmissionList,
    AdmissionObject,
}

/// Every proposal a client can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ProposeTool {
    DeletePod,
    Scale,
    Restart,
    Cordon,
    Uncordon,
    Drain,
    HelmRollback,
    HelmUninstall,
    EditYaml,
    ArgoRefresh,
    ArgoSync,
    FluxReconcile,
    FluxSuspend,
    FluxResume,
    RolloutAction,
}

/// One tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum McpTool {
    /// The contexts the user exposed, names only.
    Contexts,
    /// One of the assistant's reads.
    Read(ReadTool),
    /// Another read.
    More(MoreRead),
    /// A proposal.
    Propose(ProposeTool),
    /// Where a proposal stands.
    Status,
    /// The SRE agent's issues: the outbox first, then open issues (Wave 32).
    Issues,
    /// One SRE agent issue by id (Wave 32).
    Issue,
}

impl MoreRead {
    const ALL: [Self; 22] = [
        Self::ListKind,
        Self::KindDetail,
        Self::Yaml,
        Self::NodeMetrics,
        Self::ServerVersion,
        Self::ApiResources,
        Self::HelmRelease,
        Self::ArgoApps,
        Self::ArgoAppSets,
        Self::ArgoProjects,
        Self::ArgoApp,
        Self::FluxList,
        Self::FluxObject,
        Self::Rollouts,
        Self::Rollout,
        Self::GatewayKinds,
        Self::GatewayList,
        Self::GatewayObject,
        Self::ServiceRoutes,
        Self::AdmissionKinds,
        Self::AdmissionList,
        Self::AdmissionObject,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::ListKind => "list_kind",
            Self::KindDetail => "read_kind_detail",
            Self::Yaml => "read_yaml",
            Self::NodeMetrics => "read_node_metrics",
            Self::ServerVersion => "read_server_version",
            Self::ApiResources => "read_api_resources",
            Self::HelmRelease => "read_helm_release",
            Self::ArgoApps => "list_argo_apps",
            Self::ArgoAppSets => "list_argo_appsets",
            Self::ArgoProjects => "list_argo_projects",
            Self::ArgoApp => "read_argo_app",
            Self::FluxList => "list_flux",
            Self::FluxObject => "read_flux",
            Self::Rollouts => "list_rollouts",
            Self::Rollout => "read_rollout",
            Self::GatewayKinds => "read_gateway_kinds",
            Self::GatewayList => "list_gateway",
            Self::GatewayObject => "read_gateway",
            Self::ServiceRoutes => "read_service_routes",
            Self::AdmissionKinds => "read_admission_kinds",
            Self::AdmissionList => "list_admission",
            Self::AdmissionObject => "read_admission",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::ListKind => {
                "List objects of one kind (Pod, Deployment, Service, ...). Secrets list key names only."
            }
            Self::KindDetail => {
                "Read the detail of one object. Not for Secret or ConfigMap: use their key reads."
            }
            Self::Yaml => "Read one object's YAML, credentials masked. Never a Secret.",
            Self::NodeMetrics => "Read node CPU and memory use from the metrics server.",
            Self::ServerVersion => "Read the API server's version.",
            Self::ApiResources => "List the API groups and kinds the cluster serves.",
            Self::HelmRelease => {
                "Read one Helm release and its revision history. No values, manifest or notes."
            }
            Self::ArgoApps => "List Argo CD Applications.",
            Self::ArgoAppSets => "List Argo CD ApplicationSets.",
            Self::ArgoProjects => "List Argo CD AppProjects.",
            Self::ArgoApp => "Read one Argo CD Application.",
            Self::FluxList => "List Flux objects of one kind.",
            Self::FluxObject => "Read one Flux object.",
            Self::Rollouts => "List Argo Rollouts.",
            Self::Rollout => "Read one Argo Rollout and its analysis runs.",
            Self::GatewayKinds => "Say which Gateway API kinds are served.",
            Self::GatewayList => "List Gateway API objects of one kind.",
            Self::GatewayObject => "Read one Gateway API object.",
            Self::ServiceRoutes => "List the routes that send traffic to a Service.",
            Self::AdmissionKinds => "Say which admission kinds are served.",
            Self::AdmissionList => "List admission webhooks or policies of one kind.",
            Self::AdmissionObject => "Read one admission webhook or policy.",
        }
    }

    fn schema(self) -> Value {
        let (props, required): (&[(&str, Value)], &[&str]) = match self {
            Self::ListKind => (&[kind(), namespace()], &["kind"]),
            Self::KindDetail | Self::Yaml => (&[kind(), namespace(), name()], &["kind", "name"]),
            Self::NodeMetrics
            | Self::ServerVersion
            | Self::ApiResources
            | Self::GatewayKinds
            | Self::AdmissionKinds => (&[], &[]),
            Self::HelmRelease | Self::ArgoApp | Self::Rollout | Self::ServiceRoutes => {
                (&[namespace(), name()], &["namespace", "name"])
            }
            Self::ArgoApps | Self::ArgoAppSets | Self::ArgoProjects | Self::Rollouts => {
                (&[namespace()], &[])
            }
            Self::FluxList => (&[flux_kind(), namespace()], &["flux_kind"]),
            Self::FluxObject => (
                &[flux_kind(), namespace(), name()],
                &["flux_kind", "namespace", "name"],
            ),
            Self::GatewayList => (&[gateway_kind(), namespace()], &["gateway_kind"]),
            Self::GatewayObject => (
                &[gateway_kind(), namespace(), name()],
                &["gateway_kind", "name"],
            ),
            Self::AdmissionList => (&[admission_kind()], &["admission_kind"]),
            Self::AdmissionObject => (&[admission_kind(), name()], &["admission_kind", "name"]),
        };
        object_schema(props, required, true)
    }
}

impl ProposeTool {
    const ALL: [Self; 15] = [
        Self::DeletePod,
        Self::Scale,
        Self::Restart,
        Self::Cordon,
        Self::Uncordon,
        Self::Drain,
        Self::HelmRollback,
        Self::HelmUninstall,
        Self::EditYaml,
        Self::ArgoRefresh,
        Self::ArgoSync,
        Self::FluxReconcile,
        Self::FluxSuspend,
        Self::FluxResume,
        Self::RolloutAction,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::DeletePod => "propose_delete_pod",
            Self::Scale => "propose_scale",
            Self::Restart => "propose_restart",
            Self::Cordon => "propose_cordon",
            Self::Uncordon => "propose_uncordon",
            Self::Drain => "propose_drain",
            Self::HelmRollback => "propose_helm_rollback",
            Self::HelmUninstall => "propose_helm_uninstall",
            Self::EditYaml => "propose_edit_yaml",
            Self::ArgoRefresh => "propose_argo_refresh",
            Self::ArgoSync => "propose_argo_sync",
            Self::FluxReconcile => "propose_flux_reconcile",
            Self::FluxSuspend => "propose_flux_suspend",
            Self::FluxResume => "propose_flux_resume",
            Self::RolloutAction => "propose_rollout_action",
        }
    }

    fn what(self) -> &'static str {
        match self {
            Self::DeletePod => "deleting a pod",
            Self::Scale => "scaling a Deployment",
            Self::Restart => "a rolling restart of a Deployment",
            Self::Cordon => "cordoning a node",
            Self::Uncordon => "uncordoning a node",
            Self::Drain => "draining a node",
            Self::HelmRollback => "rolling a Helm release back",
            Self::HelmUninstall => "uninstalling a Helm release",
            Self::EditYaml => {
                "replacing an object with edited YAML (from read_yaml, unmasked parts only)"
            }
            Self::ArgoRefresh => "an Argo CD refresh",
            Self::ArgoSync => "an Argo CD sync",
            Self::FluxReconcile => "a Flux reconcile",
            Self::FluxSuspend => "suspending a Flux object",
            Self::FluxResume => "resuming a Flux object",
            Self::RolloutAction => "an Argo Rollouts action",
        }
    }

    fn schema(self) -> Value {
        let why = ("why", json!({"type": "string"}));
        let int = |min: i64| json!({"type": "integer", "minimum": min});
        let (props, required): (Vec<(&str, Value)>, Vec<&str>) = match self {
            Self::DeletePod | Self::Scale | Self::Restart | Self::HelmUninstall => {
                let mut p = vec![namespace(), name(), why];
                let mut r = vec!["namespace", "name", "why"];
                if self == Self::Scale {
                    p.push(("replicas", int(0)));
                    r.push("replicas");
                }
                (p, r)
            }
            Self::Cordon | Self::Uncordon | Self::Drain => (vec![name(), why], vec!["name", "why"]),
            Self::HelmRollback => (
                vec![
                    namespace(),
                    name(),
                    ("to", int(1)),
                    ("current_revision", int(1)),
                    why,
                ],
                vec!["namespace", "name", "to", "current_revision", "why"],
            ),
            Self::EditYaml => (
                vec![
                    kind(),
                    namespace(),
                    name(),
                    ("yaml", json!({"type": "string"})),
                    why,
                ],
                vec!["kind", "name", "yaml", "why"],
            ),
            Self::ArgoRefresh => (
                vec![
                    namespace(),
                    name(),
                    ("hard", json!({"type": "boolean"})),
                    why,
                ],
                vec!["namespace", "name", "why"],
            ),
            // Wave 29: the sync options by the names `kubecortex_core::SyncOptions` and the
            // app's dialog use; each is off when left out.
            Self::ArgoSync => {
                let mut props = vec![namespace(), name()];
                props.extend(
                    ARGO_SYNC_OPTIONS
                        .iter()
                        .map(|o| (*o, json!({"type": "boolean"}))),
                );
                props.push(why);
                (props, vec!["namespace", "name", "why"])
            }
            Self::FluxReconcile | Self::FluxSuspend | Self::FluxResume => (
                vec![flux_kind(), namespace(), name(), why],
                vec!["flux_kind", "namespace", "name", "why"],
            ),
            Self::RolloutAction => (
                vec![
                    namespace(),
                    name(),
                    (
                        "action",
                        json!({"enum": ["pause", "resume", "promote", "promote_full", "abort", "retry"]}),
                    ),
                    why,
                ],
                vec!["namespace", "name", "action", "why"],
            ),
        };
        object_schema(&props, &required, true)
    }
}

/// The boolean sync options `propose_argo_sync` takes, named as `kubecortex_core::SyncOptions`.
pub(crate) const ARGO_SYNC_OPTIONS: [&str; 6] = [
    "prune",
    "dry_run",
    "apply_only",
    "force",
    "replace",
    "server_side_apply",
];

fn namespace() -> (&'static str, Value) {
    ("namespace", json!({"type": "string"}))
}

fn name() -> (&'static str, Value) {
    ("name", json!({"type": "string"}))
}

fn kind() -> (&'static str, Value) {
    let kinds: Vec<&str> = kubecortex_core::ResourceKind::ALL
        .iter()
        .map(|k| k.as_str())
        .collect();
    ("kind", json!({"enum": kinds}))
}

fn flux_kind() -> (&'static str, Value) {
    let kinds: Vec<&str> = kubecortex_core::FluxResourceKind::ALL
        .iter()
        .map(|k| k.kind_name())
        .collect();
    ("flux_kind", json!({"enum": kinds}))
}

fn gateway_kind() -> (&'static str, Value) {
    let kinds: Vec<&str> = kubecortex_core::GatewayKind::ALL
        .iter()
        .map(|k| k.kind_name())
        .collect();
    ("gateway_kind", json!({"enum": kinds}))
}

fn admission_kind() -> (&'static str, Value) {
    let kinds: Vec<&str> = kubecortex_core::AdmissionKind::ALL
        .iter()
        .map(|k| k.kind_name())
        .collect();
    ("admission_kind", json!({"enum": kinds}))
}

/// An object schema; `with_context` adds the required `context` every cluster tool takes.
fn object_schema(props: &[(&str, Value)], required: &[&str], with_context: bool) -> Value {
    let mut properties = Map::new();
    let mut needed: Vec<&str> = Vec::new();
    if with_context {
        properties.insert("context".to_owned(), json!({"type": "string"}));
        needed.push("context");
    }
    for (key, schema) in props {
        properties.insert((*key).to_owned(), schema.clone());
    }
    needed.extend_from_slice(required);
    json!({
        "type": "object",
        "properties": properties,
        "required": needed,
        "additionalProperties": false,
    })
}

impl McpTool {
    /// Every tool, in the order `tools/list` gives them.
    pub(crate) fn all() -> Vec<Self> {
        let mut out = vec![Self::Contexts];
        out.extend(ReadTool::ALL.iter().copied().map(Self::Read));
        out.extend(MoreRead::ALL.iter().copied().map(Self::More));
        out.extend(ProposeTool::ALL.iter().copied().map(Self::Propose));
        out.push(Self::Status);
        out.push(Self::Issues);
        out.push(Self::Issue);
        out
    }

    /// The name a client calls it by.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Contexts => "list_contexts",
            Self::Read(t) => t.name(),
            Self::More(t) => t.name(),
            Self::Propose(t) => t.name(),
            Self::Status => "proposal_status",
            Self::Issues => "kubecortex_issues",
            Self::Issue => "kubecortex_issue",
        }
    }

    /// The tool called `name`; `None` for any other (an unknown tool is refused).
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::all().into_iter().find(|t| t.name() == name)
    }

    pub(crate) fn description(self) -> String {
        match self {
            Self::Contexts => "List the contexts the user exposed to MCP clients.".to_owned(),
            Self::Read(t) => t.description().to_owned(),
            Self::More(t) => t.description().to_owned(),
            Self::Propose(t) => format!(
                "Propose {} for the user to review in the app. Nothing runs: the call returns a \
                 proposal id at once; poll proposal_status. The user confirms or declines.",
                t.what()
            ),
            Self::Status => "Read where one of your proposals stands: pending, in_review, \
                             confirmed (with the result), declined, expired or pull_request_draft (a \
                             production context: never run here)."
                .to_owned(),
            Self::Issues => "List the issues the SRE agent found on the contexts the user \
                             exposed: ones the user sent to you first, then open ones. Read only."
                .to_owned(),
            Self::Issue => "Read one SRE agent issue by id: its evidence, what changed before and \
                            the handoff text. Reading a sent issue tells the app you picked it up. \
                            Read only: it changes nothing on a cluster."
                .to_owned(),
        }
    }

    fn schema(self) -> Value {
        match self {
            Self::Contexts => object_schema(&[], &[], false),
            Self::Read(_) => object_schema(&[namespace(), name()], &[], true),
            Self::More(t) => t.schema(),
            Self::Propose(t) => t.schema(),
            Self::Status => object_schema(
                &[("proposal", json!({"type": "integer", "minimum": 1}))],
                &["proposal"],
                false,
            ),
            Self::Issues => object_schema(&[], &[], false),
            Self::Issue => object_schema(
                &[("id", json!({"type": "string", "maxLength": 400}))],
                &["id"],
                false,
            ),
        }
    }

    /// The argument names its schema allows; any other key is refused.
    pub(crate) fn argument_names(self) -> Vec<String> {
        self.schema()
            .get("properties")
            .and_then(Value::as_object)
            .map_or_default(|props| props.keys().cloned().collect())
    }

    /// Whether it only reads. A proposal changes nothing on a cluster either, but it records a
    /// request in the app, so it is not marked read-only.
    pub(crate) fn read_only(self) -> bool {
        match self {
            Self::Contexts
            | Self::Read(_)
            | Self::More(_)
            | Self::Status
            | Self::Issues
            | Self::Issue => true,
            Self::Propose(_) => false,
        }
    }

    /// The tool as `tools/list` gives it: name, description, `inputSchema` and the
    /// annotations of MCP 2025-03-26 (`readOnlyHint`, `destructiveHint`, `idempotentHint`,
    /// `openWorldHint`).
    pub(crate) fn listing(self) -> Value {
        json!({
            "name": self.name(),
            "description": self.description(),
            "inputSchema": self.schema(),
            "annotations": {
                "readOnlyHint": self.read_only(),
                "destructiveHint": false,
                "idempotentHint": self.read_only(),
                "openWorldHint": false,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_round_trip() {
        // derived: MCP 2025-03-26 tools/list (a tool is called by its unique name).
        let all = McpTool::all();
        let mut names: Vec<&str> = all.iter().map(|t| t.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len());
        for tool in all {
            assert_eq!(McpTool::from_name(tool.name()), Some(tool));
        }
        assert_eq!(McpTool::from_name("reveal_secret"), None);
    }

    #[test]
    fn every_schema_is_an_object_and_cluster_tools_need_a_context() {
        // derived: MCP 2025-03-26: inputSchema is a JSON Schema with "type": "object"; this
        // design: every cluster tool names its context so exposure is checked (P6).
        for tool in McpTool::all() {
            let listing = tool.listing();
            assert_eq!(listing["inputSchema"]["type"], "object", "{}", tool.name());
            let required = listing["inputSchema"]["required"].as_array().unwrap();
            let needs = required.iter().any(|r| r == "context");
            let cluster = !matches!(
                tool,
                McpTool::Contexts | McpTool::Status | McpTool::Issues | McpTool::Issue
            );
            assert_eq!(needs, cluster, "{}", tool.name());
        }
    }

    #[test]
    fn no_tool_reveals_execs_or_forwards() {
        // derived: rule D7 and decision P6 as built: reveals, exec, node shells and port
        // forwards are not offered to clients.
        for tool in McpTool::all() {
            let n = tool.name();
            for banned in ["reveal", "exec", "shell", "forward", "values", "confirm"] {
                assert!(!n.contains(banned), "{n}");
            }
        }
    }
}
