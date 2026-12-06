//! One converter per kind: an object into its key and [`KindRow`], cells in
//! `KindList::columns` order with every tone set here (rule C5).

use super::access_rows::{
    BindingFacts, bound_roles, bound_roles_unknown, cluster_role_binding_cells, role_binding_cells,
    service_account_cells,
};
use super::common::{converted, unknown};
use super::config_rows::{config_map_cells, hpa_cells};
use super::join::Aux;
use super::network_rows::{
    EndpointCounts, endpoints_cell, ingress_cells, network_policy_cells, service_cells,
};
use super::storage_rows::{pv_cells, pvc_cells, storage_class_cells};
use super::workload_rows::{cron_job_cells, daemon_set_cells, job_cells, stateful_set_cells};
use crate::kube_backend::convert::RowError;
use crate::kube_backend::raw_watch::Converted;
use kubecortex_core::{Cell, KindList, KindRow, ResourceKind};
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Service, ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use std::collections::BTreeMap;

fn width(list: KindList) -> usize {
    list.columns().len()
}

pub(super) fn stateful_set(o: &StatefulSet) -> Converted<KindRow> {
    let list = KindList::StatefulSets;
    converted(ResourceKind::StatefulSet, width(list), &o.metadata, |m| {
        stateful_set_cells(o, m)
    })
}

pub(super) fn daemon_set(o: &DaemonSet) -> Converted<KindRow> {
    let list = KindList::DaemonSets;
    converted(ResourceKind::DaemonSet, width(list), &o.metadata, |m| {
        daemon_set_cells(o, m)
    })
}

pub(super) fn job(o: &Job) -> Converted<KindRow> {
    converted(ResourceKind::Job, width(KindList::Jobs), &o.metadata, |m| {
        job_cells(o, m)
    })
}

pub(super) fn cron_job(o: &CronJob) -> Converted<KindRow> {
    let list = KindList::CronJobs;
    converted(ResourceKind::CronJob, width(list), &o.metadata, |m| {
        cron_job_cells(o, m)
    })
}

/// A service's row with its Endpoints cell given.
pub(super) fn service_with(o: &Service, endpoints: Cell) -> Converted<KindRow> {
    converted(
        ResourceKind::Service,
        width(KindList::Services),
        &o.metadata,
        |m| service_cells(o, m, endpoints),
    )
}

pub(super) fn ingress(o: &Ingress) -> Converted<KindRow> {
    let list = KindList::Ingresses;
    converted(ResourceKind::Ingress, width(list), &o.metadata, |m| {
        ingress_cells(o, m)
    })
}

pub(super) fn network_policy(o: &NetworkPolicy) -> Converted<KindRow> {
    let list = KindList::NetworkPolicies;
    converted(ResourceKind::NetworkPolicy, width(list), &o.metadata, |m| {
        network_policy_cells(o, m)
    })
}

pub(super) fn config_map(o: &ConfigMap) -> Converted<KindRow> {
    let list = KindList::ConfigMaps;
    converted(ResourceKind::ConfigMap, width(list), &o.metadata, |m| {
        Ok(config_map_cells(o, m))
    })
}

pub(super) fn hpa(o: &HorizontalPodAutoscaler) -> Converted<KindRow> {
    let list = KindList::Autoscalers;
    converted(
        ResourceKind::HorizontalPodAutoscaler,
        width(list),
        &o.metadata,
        |m| hpa_cells(o, m),
    )
}

pub(super) fn pvc(o: &PersistentVolumeClaim) -> Converted<KindRow> {
    let list = KindList::VolumeClaims;
    converted(
        ResourceKind::PersistentVolumeClaim,
        width(list),
        &o.metadata,
        |m| pvc_cells(o, m),
    )
}

pub(super) fn pv(o: &PersistentVolume) -> Converted<KindRow> {
    let list = KindList::Volumes;
    converted(
        ResourceKind::PersistentVolume,
        width(list),
        &o.metadata,
        |m| pv_cells(o, m),
    )
}

pub(super) fn storage_class(o: &StorageClass) -> Converted<KindRow> {
    let list = KindList::StorageClasses;
    converted(ResourceKind::StorageClass, width(list), &o.metadata, |m| {
        Ok(storage_class_cells(o, m))
    })
}

/// A service account's row with its Bound roles cell given.
pub(super) fn service_account_with(o: &ServiceAccount, bound: Cell) -> Converted<KindRow> {
    let list = KindList::ServiceAccounts;
    converted(
        ResourceKind::ServiceAccount,
        width(list),
        &o.metadata,
        |m| Ok(service_account_cells(o, m, bound)),
    )
}

pub(super) fn role_binding(o: &RoleBinding) -> Converted<KindRow> {
    converted(
        ResourceKind::RoleBinding,
        width(KindList::Roles),
        &o.metadata,
        |m| role_binding_cells(o, m),
    )
}

pub(super) fn cluster_role_binding(o: &ClusterRoleBinding) -> Converted<KindRow> {
    let list = KindList::Roles;
    converted(
        ResourceKind::ClusterRoleBinding,
        width(list),
        &o.metadata,
        |m| cluster_role_binding_cells(o, m),
    )
}

/// Endpoints of one slice, attributed to its service by the `kubernetes.io/service-name` label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SliceCount {
    pub(super) namespace: String,
    /// Empty when the slice does not name a service.
    pub(super) service: String,
    pub(super) counts: EndpointCounts,
}

/// The rows of a service list: each Endpoints cell from the `EndpointSlices`, `Unknown` with the
/// reason while they load or when they cannot be read.
pub(super) fn service_rows(
    services: &[Service],
    slices: &[Aux<SliceCount>],
) -> Result<Vec<KindRow>, RowError> {
    let mut totals: BTreeMap<(&str, &str), EndpointCounts> = BTreeMap::new();
    if let Some(Aux::Ready(list)) = slices.first() {
        for slice in list.iter().filter(|s| !s.service.is_empty()) {
            let entry = totals
                .entry((slice.namespace.as_str(), slice.service.as_str()))
                .or_insert(EndpointCounts { ready: 0, total: 0 });
            entry.ready = entry.ready.saturating_add(slice.counts.ready);
            entry.total = entry.total.saturating_add(slice.counts.total);
        }
    }
    let mut rows = Vec::with_capacity(services.len());
    for service in services {
        let namespace = service.metadata.namespace.as_deref().unwrap_or_default();
        let name = service.metadata.name.as_deref().unwrap_or_default();
        let cell = match slices.first() {
            Some(Aux::Ready(_)) => endpoints_cell(service, totals.get(&(namespace, name)).copied()),
            Some(Aux::Unavailable(why)) => unknown(format!("endpoint slices: {why}")),
            Some(Aux::Loading) | None => unknown("endpoint slices are still loading"),
        };
        rows.push(service_with(service, cell).1?);
    }
    Ok(rows)
}

/// The rows of a service account list: Bound roles from both kinds of binding. If either list
/// is missing the cell is `Unknown`: half of the bindings would give a count that is too low.
pub(super) fn service_account_rows(
    accounts: &[ServiceAccount],
    bindings: &[Aux<BindingFacts>],
) -> Result<Vec<KindRow>, RowError> {
    let mut all: Vec<BindingFacts> = Vec::new();
    let mut missing: Option<String> = None;
    for list in bindings {
        match list {
            Aux::Ready(items) => all.extend(items.iter().cloned()),
            Aux::Unavailable(why) => missing = Some(why.clone()),
            Aux::Loading => {
                missing.get_or_insert_with(|| "the bindings are still loading".to_owned());
            }
        }
    }
    let mut rows = Vec::with_capacity(accounts.len());
    for account in accounts {
        let namespace = account.metadata.namespace.as_deref().unwrap_or_default();
        let name = account.metadata.name.as_deref().unwrap_or_default();
        let cell = match &missing {
            Some(why) => bound_roles_unknown(why),
            None => Cell::Number(bound_roles(namespace, name, &all)),
        };
        rows.push(service_account_with(account, cell).1?);
    }
    Ok(rows)
}
