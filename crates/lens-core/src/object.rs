//! Which object an action or read is aimed at.

use crate::ContextId;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A kind of cluster object the app handles. Closed on purpose (rule A3): later waves add
/// variants, and every `match` over it must then be revisited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ResourceKind {
    /// `v1` `Pod`.
    Pod,
    /// `v1` `Namespace`.
    Namespace,
    /// `v1` `Event`.
    Event,
    /// `apps/v1` `Deployment`.
    Deployment,
    /// `v1` `Node`.
    Node,
}

impl ResourceKind {
    /// The Kubernetes kind name, for example `Pod`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pod => "Pod",
            Self::Namespace => "Namespace",
            Self::Event => "Event",
            Self::Deployment => "Deployment",
            Self::Node => "Node",
        }
    }

    /// Whether objects of this kind live inside a namespace.
    pub fn is_namespaced(self) -> bool {
        match self {
            Self::Pod | Self::Event | Self::Deployment => true,
            Self::Namespace | Self::Node => false,
        }
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One object in one context: everything a confirmation must name (rule A4).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObjectRef {
    /// The context the object lives in.
    pub context: ContextId,
    /// Its namespace; `None` for cluster-scoped kinds.
    pub namespace: Option<String>,
    /// Its kind.
    pub kind: ResourceKind,
    /// Its name.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_names_are_the_kubernetes_kind_names() {
        // provenance: derived from the Kubernetes API reference (core/v1 kinds Pod, Namespace,
        // Event), read 2026-11-29.
        assert_eq!(ResourceKind::Pod.as_str(), "Pod");
        assert_eq!(ResourceKind::Namespace.to_string(), "Namespace");
        assert_eq!(ResourceKind::Event.as_str(), "Event");
        // apps/v1 Deployment and core/v1 Node, same reference.
        assert_eq!(ResourceKind::Deployment.as_str(), "Deployment");
        assert_eq!(ResourceKind::Node.to_string(), "Node");
    }

    #[test]
    fn namespaces_and_nodes_are_cluster_scoped() {
        // provenance: derived from the Kubernetes API reference: Namespace and Node are
        // cluster-scoped; Pod, Event and Deployment are namespaced (read 2026-11-29).
        assert!(ResourceKind::Pod.is_namespaced());
        assert!(ResourceKind::Event.is_namespaced());
        assert!(ResourceKind::Deployment.is_namespaced());
        assert!(!ResourceKind::Namespace.is_namespaced());
        assert!(!ResourceKind::Node.is_namespaced());
    }
}
