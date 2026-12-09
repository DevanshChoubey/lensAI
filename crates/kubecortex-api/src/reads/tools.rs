//! The reads an AI tool may ask for: thirteen reads. The set is closed (rule A3) and is not
//! KubeCortex's tool list: nothing here can write to a cluster, read a Secret value or run a
//! command (rules A4, A10, D7).

use kubecortex_core::SourceKind;

/// One read an AI tool can ask for. Each runs through the same code a screen uses (rule C5).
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
