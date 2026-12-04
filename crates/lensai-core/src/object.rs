//! Which object an action or read is aimed at.

use crate::{ContextId, GatedPatchTarget};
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
    /// `apps/v1` `StatefulSet`.
    StatefulSet,
    /// `apps/v1` `DaemonSet`.
    DaemonSet,
    /// `batch/v1` `Job`.
    Job,
    /// `batch/v1` `CronJob`.
    CronJob,
    /// `v1` `Service`.
    Service,
    /// `networking.k8s.io/v1` `Ingress`.
    Ingress,
    /// `networking.k8s.io/v1` `NetworkPolicy`.
    NetworkPolicy,
    /// `v1` `ConfigMap`.
    ConfigMap,
    /// `v1` `Secret`.
    Secret,
    /// `autoscaling/v2` `HorizontalPodAutoscaler`.
    HorizontalPodAutoscaler,
    /// `v1` `PersistentVolumeClaim`.
    PersistentVolumeClaim,
    /// `v1` `PersistentVolume`.
    PersistentVolume,
    /// `storage.k8s.io/v1` `StorageClass`.
    StorageClass,
    /// `v1` `ServiceAccount`.
    ServiceAccount,
    /// `rbac.authorization.k8s.io/v1` `RoleBinding`.
    RoleBinding,
    /// `rbac.authorization.k8s.io/v1` `ClusterRoleBinding`.
    ClusterRoleBinding,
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
            Self::StatefulSet => "StatefulSet",
            Self::DaemonSet => "DaemonSet",
            Self::Job => "Job",
            Self::CronJob => "CronJob",
            Self::Service => "Service",
            Self::Ingress => "Ingress",
            Self::NetworkPolicy => "NetworkPolicy",
            Self::ConfigMap => "ConfigMap",
            Self::Secret => "Secret",
            Self::HorizontalPodAutoscaler => "HorizontalPodAutoscaler",
            Self::PersistentVolumeClaim => "PersistentVolumeClaim",
            Self::PersistentVolume => "PersistentVolume",
            Self::StorageClass => "StorageClass",
            Self::ServiceAccount => "ServiceAccount",
            Self::RoleBinding => "RoleBinding",
            Self::ClusterRoleBinding => "ClusterRoleBinding",
        }
    }

    /// The `apiVersion` the kind is served under, for example `apps/v1`. Used to check that an
    /// edited document still names the object it was opened for.
    pub fn api_version(self) -> &'static str {
        match self {
            Self::Pod
            | Self::Namespace
            | Self::Event
            | Self::Node
            | Self::Service
            | Self::ConfigMap
            | Self::Secret
            | Self::PersistentVolumeClaim
            | Self::PersistentVolume
            | Self::ServiceAccount => "v1",
            Self::Deployment | Self::StatefulSet | Self::DaemonSet => "apps/v1",
            Self::Job | Self::CronJob => "batch/v1",
            Self::Ingress | Self::NetworkPolicy => "networking.k8s.io/v1",
            Self::HorizontalPodAutoscaler => "autoscaling/v2",
            Self::StorageClass => "storage.k8s.io/v1",
            Self::RoleBinding | Self::ClusterRoleBinding => "rbac.authorization.k8s.io/v1",
        }
    }

    /// The API group of [`ResourceKind::api_version`]; empty for the core group.
    pub fn api_group(self) -> &'static str {
        self.api_version()
            .split_once('/')
            .map_or("", |(group, _)| group)
    }

    /// The resource name the API's URLs use, for example `statefulsets`.
    pub fn plural(self) -> &'static str {
        match self {
            Self::Pod => "pods",
            Self::Namespace => "namespaces",
            Self::Event => "events",
            Self::Deployment => "deployments",
            Self::Node => "nodes",
            Self::StatefulSet => "statefulsets",
            Self::DaemonSet => "daemonsets",
            Self::Job => "jobs",
            Self::CronJob => "cronjobs",
            Self::Service => "services",
            Self::Ingress => "ingresses",
            Self::NetworkPolicy => "networkpolicies",
            Self::ConfigMap => "configmaps",
            Self::Secret => "secrets",
            Self::HorizontalPodAutoscaler => "horizontalpodautoscalers",
            Self::PersistentVolumeClaim => "persistentvolumeclaims",
            Self::PersistentVolume => "persistentvolumes",
            Self::StorageClass => "storageclasses",
            Self::ServiceAccount => "serviceaccounts",
            Self::RoleBinding => "rolebindings",
            Self::ClusterRoleBinding => "clusterrolebindings",
        }
    }

    /// Every kind, in declaration order.
    pub const ALL: [Self; 21] = [
        Self::Pod,
        Self::Namespace,
        Self::Event,
        Self::Deployment,
        Self::Node,
        Self::StatefulSet,
        Self::DaemonSet,
        Self::Job,
        Self::CronJob,
        Self::Service,
        Self::Ingress,
        Self::NetworkPolicy,
        Self::ConfigMap,
        Self::Secret,
        Self::HorizontalPodAutoscaler,
        Self::PersistentVolumeClaim,
        Self::PersistentVolume,
        Self::StorageClass,
        Self::ServiceAccount,
        Self::RoleBinding,
        Self::ClusterRoleBinding,
    ];

    /// The kind whose Kubernetes name is `name` (`Service`), as an event's involved object or a
    /// link spells it; `None` for a kind the app does not handle. Case-sensitive, like the API.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// Whether objects of this kind live inside a namespace.
    pub fn is_namespaced(self) -> bool {
        match self {
            Self::Pod
            | Self::Event
            | Self::Deployment
            | Self::StatefulSet
            | Self::DaemonSet
            | Self::Job
            | Self::CronJob
            | Self::Service
            | Self::Ingress
            | Self::NetworkPolicy
            | Self::ConfigMap
            | Self::Secret
            | Self::HorizontalPodAutoscaler
            | Self::PersistentVolumeClaim
            | Self::ServiceAccount
            | Self::RoleBinding => true,
            Self::Namespace
            | Self::Node
            | Self::PersistentVolume
            | Self::StorageClass
            | Self::ClusterRoleBinding => false,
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

impl ObjectRef {
    /// The same object with the group, version and plural its API path needs.
    pub fn patch_target(&self) -> GatedPatchTarget {
        let api_version = self.kind.api_version();
        GatedPatchTarget {
            context: self.context.clone(),
            group: self.kind.api_group().to_owned(),
            version: api_version
                .rsplit_once('/')
                .map_or(api_version, |(_, version)| version)
                .to_owned(),
            kind: self.kind.as_str().to_owned(),
            plural: self.kind.plural().to_owned(),
            namespace: self.namespace.clone(),
            name: self.name.clone(),
        }
    }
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
    fn a_kind_is_found_by_its_kubernetes_name_and_only_by_it() {
        // provenance: derived: `from_name` is the inverse of `as_str` over every kind, and the
        // API's kind names are case-sensitive; ALL has each of the 21 kinds once.
        for kind in ResourceKind::ALL {
            assert_eq!(ResourceKind::from_name(kind.as_str()), Some(kind));
        }
        let mut names: Vec<&str> = ResourceKind::ALL.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 21);
        assert_eq!(ResourceKind::from_name("service"), None);
        assert_eq!(ResourceKind::from_name("Widget"), None);
    }

    #[test]
    fn api_versions_are_the_group_and_version_the_kinds_are_served_under() {
        // provenance: derived from the Kubernetes API reference, read 2026-11-29: Pod and Node
        // are core/v1, Deployment and StatefulSet apps/v1, CronJob batch/v1, Ingress
        // networking.k8s.io/v1, HorizontalPodAutoscaler autoscaling/v2, StorageClass
        // storage.k8s.io/v1, RoleBinding rbac.authorization.k8s.io/v1.
        assert_eq!(ResourceKind::Pod.api_version(), "v1");
        assert_eq!(ResourceKind::Node.api_version(), "v1");
        assert_eq!(ResourceKind::Deployment.api_version(), "apps/v1");
        assert_eq!(ResourceKind::StatefulSet.api_version(), "apps/v1");
        assert_eq!(ResourceKind::CronJob.api_version(), "batch/v1");
        assert_eq!(ResourceKind::Ingress.api_version(), "networking.k8s.io/v1");
        assert_eq!(
            ResourceKind::HorizontalPodAutoscaler.api_version(),
            "autoscaling/v2"
        );
        assert_eq!(
            ResourceKind::StorageClass.api_version(),
            "storage.k8s.io/v1"
        );
        assert_eq!(
            ResourceKind::RoleBinding.api_version(),
            "rbac.authorization.k8s.io/v1"
        );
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

    #[test]
    fn wave_four_kinds_have_their_kubernetes_names_and_scope() {
        // provenance: derived from the Kubernetes API reference (workloads, services, config and
        // storage, authorization sections), read 2026-11-29. PersistentVolume, StorageClass and
        // ClusterRoleBinding are cluster-scoped; every other new kind is namespaced.
        let namespaced = [
            (ResourceKind::StatefulSet, "StatefulSet"),
            (ResourceKind::DaemonSet, "DaemonSet"),
            (ResourceKind::Job, "Job"),
            (ResourceKind::CronJob, "CronJob"),
            (ResourceKind::Service, "Service"),
            (ResourceKind::Ingress, "Ingress"),
            (ResourceKind::NetworkPolicy, "NetworkPolicy"),
            (ResourceKind::ConfigMap, "ConfigMap"),
            (ResourceKind::Secret, "Secret"),
            (
                ResourceKind::HorizontalPodAutoscaler,
                "HorizontalPodAutoscaler",
            ),
            (ResourceKind::PersistentVolumeClaim, "PersistentVolumeClaim"),
            (ResourceKind::ServiceAccount, "ServiceAccount"),
            (ResourceKind::RoleBinding, "RoleBinding"),
        ];
        for (kind, name) in namespaced {
            assert_eq!(kind.as_str(), name);
            assert!(kind.is_namespaced(), "{name} is namespaced");
        }
        let cluster = [
            (ResourceKind::PersistentVolume, "PersistentVolume"),
            (ResourceKind::StorageClass, "StorageClass"),
            (ResourceKind::ClusterRoleBinding, "ClusterRoleBinding"),
        ];
        for (kind, name) in cluster {
            assert_eq!(kind.as_str(), name);
            assert!(!kind.is_namespaced(), "{name} is cluster-scoped");
        }
    }
}
