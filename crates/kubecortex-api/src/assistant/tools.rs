//! The tools the model may call: thirteen reads, and the pseudo-tool `propose_change` that only
//! records a proposal. The set is closed (rule A3) and is not KubeCortex's tool list: nothing here
//! can write to a cluster, read a Secret value or run a command (rules A4, A10, D7).

use kubecortex_core::{
    ContextId, ConversationId, ObjectRef, Proposal, ProposalId, ProposalKind, ReleaseRef,
    ResourceKind, SourceKind,
};
use kubecortex_llm::ToolDef;
use serde_json::{Value, json};
use std::time::SystemTime;

/// The name of the pseudo-tool that records a proposal.
pub const PROPOSE_TOOL: &str = "propose_change";

/// One read the model can ask for. Each runs through the same code a screen uses (rule C5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadTool {
    /// Pods of a namespace.
    Pods,
    /// One pod.
    Pod,
    /// One workload and its rollout state.
    Workload,
    /// Nodes.
    Nodes,
    /// Events of a namespace.
    Events,
    /// The last lines of a pod's logs, credentials masked (Wave 7 O5).
    PodLogs,
    /// Helm releases of a namespace.
    HelmReleases,
    /// Which objects differ between two revisions of a release, names only.
    HelmChanges,
    /// Network policies of a namespace.
    NetworkPolicies,
    /// The workload topology of a namespace.
    Topology,
    /// The problems list.
    Problems,
    /// The key names and sizes of a Secret, never a value.
    SecretKeys,
    /// The key names of a `ConfigMap`, never a value.
    ConfigKeys,
}

impl ReadTool {
    /// Every read, in the order they are offered to the model.
    pub const ALL: [Self; 13] = [
        Self::Pods,
        Self::Pod,
        Self::Workload,
        Self::Nodes,
        Self::Events,
        Self::PodLogs,
        Self::HelmReleases,
        Self::HelmChanges,
        Self::NetworkPolicies,
        Self::Topology,
        Self::Problems,
        Self::SecretKeys,
        Self::ConfigKeys,
    ];

    /// The name the model calls it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pods => "read_pods",
            Self::Pod => "read_pod",
            Self::Workload => "read_workload",
            Self::Nodes => "read_nodes",
            Self::Events => "read_events",
            Self::PodLogs => "read_pod_logs",
            Self::HelmReleases => "read_helm_releases",
            Self::HelmChanges => "read_helm_changes",
            Self::NetworkPolicies => "read_network_policies",
            Self::Topology => "read_topology",
            Self::Problems => "read_problems",
            Self::SecretKeys => "read_secret_keys",
            Self::ConfigKeys => "read_config_keys",
        }
    }

    /// The read called `name`, or `None` for any other name (an unknown tool is refused).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|t| t.name() == name)
    }

    /// The kind of source its result is cited as.
    pub fn source_kind(self) -> SourceKind {
        match self {
            Self::Pods | Self::Pod => SourceKind::Pods,
            Self::Workload => SourceKind::Workload,
            Self::Nodes => SourceKind::Node,
            Self::Events => SourceKind::Events,
            Self::PodLogs => SourceKind::Logs,
            Self::HelmReleases => SourceKind::HelmRelease,
            Self::HelmChanges => SourceKind::HelmChanges,
            Self::NetworkPolicies => SourceKind::NetworkPolicies,
            Self::Topology => SourceKind::Topology,
            Self::Problems => SourceKind::Problems,
            Self::SecretKeys => SourceKind::SecretKeys,
            Self::ConfigKeys => SourceKind::ConfigKeys,
        }
    }

    /// What it reads, in the words the model is told.
    pub fn description(self) -> &'static str {
        match self {
            Self::Pods => "List the pods of a namespace with their status.",
            Self::Pod => "Read one pod: status, restarts, owner.",
            Self::Workload => "Read one Deployment: replicas and rollout state.",
            Self::Nodes => "List the nodes with their conditions.",
            Self::Events => "List the recent events of a namespace.",
            Self::PodLogs => "Read the last lines of a pod's logs. Credentials are masked.",
            Self::HelmReleases => "List the Helm releases of a namespace.",
            Self::HelmChanges => "List which objects differ between two revisions of a release.",
            Self::NetworkPolicies => "List the network policies of a namespace.",
            Self::Topology => "Read which workloads talk to which in a namespace.",
            Self::Problems => "List the problems the app found.",
            Self::SecretKeys => "List the key names and sizes of a Secret. Never a value.",
            Self::ConfigKeys => "List the key names of a ConfigMap. Never a value.",
        }
    }

    /// The tool as the model is offered it.
    pub fn def(self) -> ToolDef {
        ToolDef {
            name: self.name().to_owned(),
            description: self.description().to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "namespace": {"type": "string"},
                    "name": {"type": "string"},
                },
                "additionalProperties": false,
            }),
            read_only: true,
        }
    }
}

/// The pseudo-tool `propose_change` as the model is offered it.
pub(crate) fn propose_def() -> ToolDef {
    ToolDef {
        name: PROPOSE_TOOL.to_owned(),
        description: "Propose one change for the user to review. Nothing runs: the user opens the \
                      normal confirmation and decides."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "kind": {"enum": [
                    "delete_pod", "scale", "restart", "cordon", "uncordon", "drain", "helm_rollback"
                ]},
                "namespace": {"type": "string"},
                "name": {"type": "string"},
                "replicas": {"type": "integer", "minimum": 0},
                "to": {"type": "integer", "minimum": 1},
                "why": {"type": "string"},
            },
            "required": ["kind", "name", "why"],
            "additionalProperties": false,
        }),
        read_only: true,
    }
}

/// Every tool offered on a turn: the reads, then `propose_change`.
pub(crate) fn all_defs() -> Vec<ToolDef> {
    let mut defs: Vec<ToolDef> = ReadTool::ALL.iter().map(|t| t.def()).collect();
    defs.push(propose_def());
    defs
}

/// The arguments of a read. A read is always on the conversation's context: the model cannot
/// name another one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadArgs {
    /// The namespace, when the read needs one.
    pub namespace: Option<String>,
    /// The object's name, when the read is of one object.
    pub name: Option<String>,
}

impl ReadArgs {
    /// Reads the arguments the model sent. Anything but strings under the two known keys is
    /// refused with the reason (rule A1).
    ///
    /// # Errors
    ///
    /// A sentence naming what was wrong.
    pub fn parse(value: &Value) -> Result<Self, String> {
        let Some(map) = value.as_object() else {
            return Err("the arguments must be an object".to_owned());
        };
        let mut out = Self::default();
        for (key, v) in map {
            let text = v
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} must be text"))?;
            match key.as_str() {
                "namespace" => out.namespace = Some(text),
                "name" => out.name = Some(text),
                other => return Err(format!("there is no argument called {other}")),
            }
        }
        Ok(out)
    }
}

/// A proposal read from the model's arguments, before the engine gives it an id.
pub(crate) struct ProposalDraft {
    pub kind: ProposalKind,
    pub namespace: Option<String>,
    pub why: String,
}

impl ProposalDraft {
    /// Reads and validates the arguments. The target is always on `context`.
    pub(crate) fn parse(value: &Value, context: &ContextId) -> Result<Self, String> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let number = |key: &str| value.get(key).and_then(Value::as_u64);
        let kind = text("kind").ok_or("kind is required")?;
        let name = text("name").ok_or("name is required")?;
        let why = text("why").ok_or("why is required")?;
        let namespace = text("namespace");
        let object = |kind: ResourceKind, namespaced: bool| -> Result<ObjectRef, String> {
            if namespaced && namespace.is_none() {
                return Err(format!("a {kind} needs a namespace"));
            }
            Ok(ObjectRef {
                context: context.clone(),
                namespace: namespaced.then(|| namespace.clone()).flatten(),
                kind,
                name: name.clone(),
            })
        };
        let kind = match kind.as_str() {
            "delete_pod" => ProposalKind::DeletePod(object(ResourceKind::Pod, true)?),
            "scale" => {
                let replicas = number("replicas").ok_or("replicas is required")?;
                ProposalKind::Scale {
                    target: object(ResourceKind::Deployment, true)?,
                    replicas: u32::try_from(replicas).map_err(|_| "replicas is too large")?,
                }
            }
            "restart" => ProposalKind::Restart(object(ResourceKind::Deployment, true)?),
            "cordon" => ProposalKind::Cordon(object(ResourceKind::Node, false)?),
            "uncordon" => ProposalKind::Uncordon(object(ResourceKind::Node, false)?),
            "drain" => ProposalKind::Drain(object(ResourceKind::Node, false)?),
            "helm_rollback" => {
                let to = number("to").ok_or("to is required")?;
                ProposalKind::HelmRollback {
                    release: ReleaseRef {
                        context: context.clone(),
                        namespace: namespace.clone().ok_or("a release needs a namespace")?,
                        name: name.clone(),
                    },
                    to: i64::try_from(to).map_err(|_| "to is too large")?,
                }
            }
            other => return Err(format!("{other} is not a change the assistant may propose")),
        };
        Ok(Self {
            kind,
            namespace,
            why,
        })
    }

    pub(crate) fn into_proposal(
        self,
        id: ProposalId,
        conversation: ConversationId,
        context: &ContextId,
        at: SystemTime,
    ) -> Proposal {
        let title = title_of(&self.kind);
        Proposal {
            id,
            conversation,
            context: context.clone(),
            namespace: self.namespace,
            kind: self.kind,
            title,
            why: self.why,
            proposed_at: at,
        }
    }
}

/// Keeps a target name to one printable line, so a name cannot add a second line to a title.
fn one_line(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect()
}

/// The title the engine writes for a proposal, from its closed kind and target (rule A4: the
/// model never words what the user is asked to approve). Wording follows the mock.
pub(crate) fn title_of(kind: &ProposalKind) -> String {
    match kind {
        ProposalKind::DeletePod(o) => format!("Delete pod {}", one_line(&o.name)),
        ProposalKind::Scale { target, replicas } => {
            let unit = if *replicas == 1 {
                "replica"
            } else {
                "replicas"
            };
            format!(
                "Scale deployment {} to {replicas} {unit}",
                one_line(&target.name)
            )
        }
        ProposalKind::Restart(o) => format!("Restart deployment {}", one_line(&o.name)),
        ProposalKind::Cordon(o) => format!("Cordon node {}", one_line(&o.name)),
        ProposalKind::Uncordon(o) => format!("Uncordon node {}", one_line(&o.name)),
        ProposalKind::Drain(o) => format!("Drain node {}", one_line(&o.name)),
        ProposalKind::HelmRollback { release, to } => {
            format!("Roll back {} to revision {to}", one_line(&release.name))
        }
    }
}
