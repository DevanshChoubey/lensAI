//! The words and small lookups of the generic lists: what a list is called in a sentence, which
//! sidebar entry it is, where a link to an object goes, and how a cell's tone becomes a pill's.
//! Nothing here reads cluster state (rule C5): it names things.

use crate::screens::events::{Target, link_for_object};
use crate::screens::pill::PillTone;
use crate::shell::NavItem;
use lens_core::{KindList, ObjectRef, ResourceKind, Tone};

/// The list's one and many, lower case, for "Live, watching 2 services" and "No services in this
/// cluster". The mock lower-cases its `TITLES` for the same words.
pub(super) fn nouns(list: KindList) -> (&'static str, &'static str) {
    match list {
        KindList::StatefulSets => ("statefulset", "statefulsets"),
        KindList::DaemonSets => ("daemonset", "daemonsets"),
        KindList::Jobs => ("job", "jobs"),
        KindList::CronJobs => ("cronjob", "cronjobs"),
        KindList::Services => ("service", "services"),
        KindList::Ingresses => ("ingress", "ingresses"),
        KindList::NetworkPolicies => ("network policy", "network policies"),
        KindList::ConfigMaps => ("configmap", "configmaps"),
        KindList::Autoscalers => ("autoscaler", "autoscalers"),
        KindList::VolumeClaims => ("volume claim", "volume claims"),
        KindList::Volumes => ("volume", "volumes"),
        KindList::StorageClasses => ("storage class", "storage classes"),
        KindList::ServiceAccounts => ("service account", "service accounts"),
        KindList::Roles => ("role binding", "roles and bindings"),
    }
}

/// The sidebar entry of a list.
pub(in crate::screens) fn nav_item(list: KindList) -> NavItem {
    match list {
        KindList::StatefulSets => NavItem::StatefulSets,
        KindList::DaemonSets => NavItem::DaemonSets,
        KindList::Jobs => NavItem::Jobs,
        KindList::CronJobs => NavItem::CronJobs,
        KindList::Services => NavItem::Services,
        KindList::Ingresses => NavItem::Ingresses,
        KindList::NetworkPolicies => NavItem::NetworkPolicies,
        KindList::ConfigMaps => NavItem::ConfigMaps,
        KindList::Autoscalers => NavItem::Autoscalers,
        KindList::VolumeClaims => NavItem::VolumeClaims,
        KindList::Volumes => NavItem::Volumes,
        KindList::StorageClasses => NavItem::StorageClasses,
        KindList::ServiceAccounts => NavItem::ServiceAccounts,
        KindList::Roles => NavItem::RolesAndBindings,
    }
}

/// Whether every kind of the list is cluster-scoped, so the namespace scope does not narrow it.
pub(super) fn cluster_scoped(list: KindList) -> bool {
    list.kinds().iter().all(|kind| !kind.is_namespaced())
}

/// The pill tone of a cell's tone. The converter in `lens-api` chose it (rule C5).
pub(super) fn pill_tone(tone: Tone) -> PillTone {
    match tone {
        Tone::Ok => PillTone::Ok,
        Tone::Warn => PillTone::Warn,
        Tone::Bad => PillTone::Bad,
        Tone::Idle => PillTone::Idle,
    }
}

/// The screen a kind's own list lives on, when it has one. Exhaustive over [`ResourceKind`]
/// (rule A3): a new kind must say whether it has a screen.
fn screen_of(kind: ResourceKind) -> Option<NavItem> {
    match kind {
        ResourceKind::Secret => Some(NavItem::Secrets),
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node => None,
        ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => KindList::of_kind(kind).map(nav_item),
    }
}

/// Where a click on a link in a detail goes: a pod opens its detail, a kind with a screen opens
/// that screen, and anything else is plain text, never a link that goes nowhere (rule A1).
pub(super) fn link_target(object: &ObjectRef) -> Option<Target> {
    link_for_object(object).or_else(|| {
        screen_of(object.kind)
            .filter(|item| item.is_built())
            .map(Target::Screen)
    })
}
