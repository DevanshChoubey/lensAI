//! The sidebar lists from `StatefulSets` to Roles, one generic shape for all fourteen (Wave 4).
//! The columns are the design mock's `KINDS` table (`design/mock/index.html`); every cell a row
//! holds is worked out in `kubecortex-api` (rule C5).

use crate::ResourceKind;
use serde::{Deserialize, Serialize};

/// One of the fourteen "other kinds" lists. Closed (rule A3). Secrets are not here: they have
/// their own shape, because their values must never travel in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum KindList {
    /// `apps/v1` `StatefulSet`.
    StatefulSets,
    /// `apps/v1` `DaemonSet`.
    DaemonSets,
    /// `batch/v1` `Job`.
    Jobs,
    /// `batch/v1` `CronJob`.
    CronJobs,
    /// `v1` `Service`.
    Services,
    /// `networking.k8s.io/v1` `Ingress`.
    Ingresses,
    /// `networking.k8s.io/v1` `NetworkPolicy`.
    NetworkPolicies,
    /// `v1` `ConfigMap`.
    ConfigMaps,
    /// `autoscaling/v2` `HorizontalPodAutoscaler`.
    Autoscalers,
    /// `v1` `PersistentVolumeClaim`.
    VolumeClaims,
    /// `v1` `PersistentVolume`.
    Volumes,
    /// `storage.k8s.io/v1` `StorageClass`.
    StorageClasses,
    /// `v1` `ServiceAccount`.
    ServiceAccounts,
    /// `RoleBinding` and `ClusterRoleBinding`, merged in `kubecortex-api`.
    Roles,
}

impl KindList {
    /// Every list, in sidebar order.
    pub const ALL: [Self; 14] = [
        Self::StatefulSets,
        Self::DaemonSets,
        Self::Jobs,
        Self::CronJobs,
        Self::Services,
        Self::Ingresses,
        Self::NetworkPolicies,
        Self::ConfigMaps,
        Self::Autoscalers,
        Self::VolumeClaims,
        Self::Volumes,
        Self::StorageClasses,
        Self::ServiceAccounts,
        Self::Roles,
    ];

    /// The kinds the list shows: one, except Roles (`RoleBinding` then `ClusterRoleBinding`).
    pub fn kinds(self) -> &'static [ResourceKind] {
        match self {
            Self::StatefulSets => &[ResourceKind::StatefulSet],
            Self::DaemonSets => &[ResourceKind::DaemonSet],
            Self::Jobs => &[ResourceKind::Job],
            Self::CronJobs => &[ResourceKind::CronJob],
            Self::Services => &[ResourceKind::Service],
            Self::Ingresses => &[ResourceKind::Ingress],
            Self::NetworkPolicies => &[ResourceKind::NetworkPolicy],
            Self::ConfigMaps => &[ResourceKind::ConfigMap],
            Self::Autoscalers => &[ResourceKind::HorizontalPodAutoscaler],
            Self::VolumeClaims => &[ResourceKind::PersistentVolumeClaim],
            Self::Volumes => &[ResourceKind::PersistentVolume],
            Self::StorageClasses => &[ResourceKind::StorageClass],
            Self::ServiceAccounts => &[ResourceKind::ServiceAccount],
            Self::Roles => &[ResourceKind::RoleBinding, ResourceKind::ClusterRoleBinding],
        }
    }

    /// The list a kind belongs to, or `None` for kinds that have no "other kinds" list (pods,
    /// namespaces, events, deployments, nodes, and secrets, which have their own screens).
    pub fn of_kind(kind: ResourceKind) -> Option<Self> {
        match kind {
            ResourceKind::StatefulSet => Some(Self::StatefulSets),
            ResourceKind::DaemonSet => Some(Self::DaemonSets),
            ResourceKind::Job => Some(Self::Jobs),
            ResourceKind::CronJob => Some(Self::CronJobs),
            ResourceKind::Service => Some(Self::Services),
            ResourceKind::Ingress => Some(Self::Ingresses),
            ResourceKind::NetworkPolicy => Some(Self::NetworkPolicies),
            ResourceKind::ConfigMap => Some(Self::ConfigMaps),
            ResourceKind::HorizontalPodAutoscaler => Some(Self::Autoscalers),
            ResourceKind::PersistentVolumeClaim => Some(Self::VolumeClaims),
            ResourceKind::PersistentVolume => Some(Self::Volumes),
            ResourceKind::StorageClass => Some(Self::StorageClasses),
            ResourceKind::ServiceAccount => Some(Self::ServiceAccounts),
            ResourceKind::RoleBinding | ResourceKind::ClusterRoleBinding => Some(Self::Roles),
            ResourceKind::Pod
            | ResourceKind::Namespace
            | ResourceKind::Event
            | ResourceKind::Deployment
            | ResourceKind::Node
            | ResourceKind::Secret => None,
        }
    }

    /// The list's title as the mock's sidebar spells it.
    pub fn title(self) -> &'static str {
        match self {
            Self::StatefulSets => "StatefulSets",
            Self::DaemonSets => "DaemonSets",
            Self::Jobs => "Jobs",
            Self::CronJobs => "CronJobs",
            Self::Services => "Services",
            Self::Ingresses => "Ingresses",
            Self::NetworkPolicies => "Network policies",
            Self::ConfigMaps => "ConfigMaps",
            Self::Autoscalers => "Autoscalers",
            Self::VolumeClaims => "Volume claims",
            Self::Volumes => "Volumes",
            Self::StorageClasses => "Storage classes",
            Self::ServiceAccounts => "Service accounts",
            Self::Roles => "Roles and bindings",
        }
    }

    /// The column headings, as the mock's `KINDS[..].cols` (`design/mock/index.html`, read
    /// 2026-11-29). A row's `cells` follow this order, `Name` and `Namespace` included.
    pub fn columns(self) -> &'static [&'static str] {
        match self {
            Self::StatefulSets => &["Name", "Namespace", "Ready", "Service", "Age"],
            Self::DaemonSets => &[
                "Name",
                "Namespace",
                "Desired",
                "Ready",
                "Node selector",
                "Age",
            ],
            Self::Jobs => &[
                "Name",
                "Namespace",
                "Completions",
                "Duration",
                "Status",
                "Age",
            ],
            Self::CronJobs => &[
                "Name",
                "Namespace",
                "Schedule",
                "Suspended",
                "Last run",
                "Next run",
            ],
            Self::Services => &[
                "Name",
                "Namespace",
                "Type",
                "Cluster IP",
                "Ports",
                "Endpoints",
            ],
            Self::Ingresses => &["Name", "Namespace", "Class", "Hosts", "Address"],
            Self::NetworkPolicies => &["Name", "Namespace", "Pod selector", "Policy types"],
            Self::ConfigMaps => &["Name", "Namespace", "Keys", "Age"],
            Self::Autoscalers => &[
                "Name",
                "Namespace",
                "Target",
                "Min / max",
                "Replicas",
                "CPU now / target",
            ],
            Self::VolumeClaims => &["Name", "Namespace", "Status", "Volume", "Capacity", "Class"],
            Self::Volumes => &["Name", "Capacity", "Access", "Reclaim", "Status", "Claim"],
            Self::StorageClasses => &["Name", "Provisioner", "Reclaim", "Binding", "Default"],
            Self::ServiceAccounts => &["Name", "Namespace", "Bound roles", "Age"],
            Self::Roles => &["Name", "Kind", "Namespace", "Role", "Subjects"],
        }
    }

    /// Whether the list's objects live in namespaces: false for Volumes and Storage classes.
    /// Roles is true: it holds role bindings (namespaced) and cluster role bindings.
    pub fn is_namespaced(self) -> bool {
        self.kinds().iter().any(|kind| kind.is_namespaced())
    }

    /// The index in [`KindList::columns`] of the readiness cell, a [`crate::Cell::Count`] of
    /// ready out of wanted, for the lists that have one (stateful sets, daemon sets). Used by
    /// the Overview's "not ready" count.
    pub fn readiness_column(self) -> Option<usize> {
        match self {
            Self::StatefulSets => Some(2),
            Self::DaemonSets => Some(3),
            Self::Jobs
            | Self::CronJobs
            | Self::Services
            | Self::Ingresses
            | Self::NetworkPolicies
            | Self::ConfigMaps
            | Self::Autoscalers
            | Self::VolumeClaims
            | Self::Volumes
            | Self::StorageClasses
            | Self::ServiceAccounts
            | Self::Roles => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_counts_match_the_mock() {
        // provenance: observed in design/mock/index.html `KINDS` (read 2026-11-29), counting the
        // entries of each `cols` array: statefulsets 5, daemonsets 6, jobs 6, cronjobs 6,
        // services 6, ingresses 5, netpol 4, configmaps 4, hpa 6, pvc 6, pv 6, sc 5, sa 4,
        // roles 5.
        let expected = [
            (KindList::StatefulSets, 5),
            (KindList::DaemonSets, 6),
            (KindList::Jobs, 6),
            (KindList::CronJobs, 6),
            (KindList::Services, 6),
            (KindList::Ingresses, 5),
            (KindList::NetworkPolicies, 4),
            (KindList::ConfigMaps, 4),
            (KindList::Autoscalers, 6),
            (KindList::VolumeClaims, 6),
            (KindList::Volumes, 6),
            (KindList::StorageClasses, 5),
            (KindList::ServiceAccounts, 4),
            (KindList::Roles, 5),
        ];
        assert_eq!(expected.len(), KindList::ALL.len());
        for (list, count) in expected {
            assert_eq!(list.columns().len(), count, "{list:?}");
        }
    }

    #[test]
    fn column_headings_match_the_mock() {
        // provenance: observed in design/mock/index.html `KINDS` (read 2026-11-29): the first
        // and last heading of each list, and the full roles and PV lists.
        assert_eq!(
            KindList::Roles.columns(),
            ["Name", "Kind", "Namespace", "Role", "Subjects"]
        );
        assert_eq!(
            KindList::Volumes.columns(),
            ["Name", "Capacity", "Access", "Reclaim", "Status", "Claim"]
        );
        assert_eq!(KindList::StatefulSets.columns().last(), Some(&"Age"));
        assert_eq!(
            KindList::Autoscalers.columns().last(),
            Some(&"CPU now / target")
        );
        assert_eq!(KindList::CronJobs.columns().last(), Some(&"Next run"));
        for list in KindList::ALL {
            assert_eq!(list.columns().first(), Some(&"Name"), "{list:?}");
        }
    }

    #[test]
    fn only_roles_holds_two_kinds() {
        // provenance: derived from the spec (docs/plans/wave-4.md): Roles is RoleBinding plus
        // ClusterRoleBinding; every other list is one kind.
        for list in KindList::ALL {
            let want = if list == KindList::Roles { 2 } else { 1 };
            assert_eq!(list.kinds().len(), want, "{list:?}");
            for kind in list.kinds() {
                assert_eq!(KindList::of_kind(*kind), Some(list));
            }
        }
        assert_eq!(KindList::of_kind(ResourceKind::Secret), None);
        assert_eq!(KindList::of_kind(ResourceKind::Pod), None);
    }

    #[test]
    fn scope_follows_the_kinds() {
        // provenance: derived from the Kubernetes API reference: PersistentVolume and
        // StorageClass are cluster-scoped, and the mock marks `pv` and `sc` with `cluster:true`.
        assert!(!KindList::Volumes.is_namespaced());
        assert!(!KindList::StorageClasses.is_namespaced());
        assert!(KindList::Services.is_namespaced());
        assert!(KindList::Roles.is_namespaced());
    }

    #[test]
    fn a_namespace_column_exists_exactly_for_namespaced_lists() {
        // provenance: observed in the mock `KINDS` table: `pv` and `sc` have no Namespace column;
        // every other list has one.
        for list in KindList::ALL {
            let has = list.columns().contains(&"Namespace");
            assert_eq!(has, list.is_namespaced(), "{list:?}");
        }
    }

    #[test]
    fn readiness_is_a_ready_column() {
        // provenance: observed in the mock `KINDS` table: the "Ready" heading of statefulsets
        // (index 2) and daemonsets (index 3).
        for list in KindList::ALL {
            if let Some(index) = list.readiness_column() {
                assert_eq!(list.columns().get(index), Some(&"Ready"), "{list:?}");
            }
        }
        assert_eq!(KindList::StatefulSets.readiness_column(), Some(2));
        assert_eq!(KindList::DaemonSets.readiness_column(), Some(3));
        assert_eq!(KindList::Jobs.readiness_column(), None);
    }
}
