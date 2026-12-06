//! Rows for `ConfigMaps` and Autoscalers.

use super::common::{Meta, age_cell, name_cell, namespace_cell, non_negative, text, unknown};
use kubecortex_core::{Cell, Tone};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::{
    HorizontalPodAutoscaler, MetricSpec, MetricStatus,
};
use kubecortex_kube::k8s_openapi::api::core::v1::ConfigMap;
use std::collections::BTreeMap;

/// `ConfigMaps`: Name, Namespace, Keys, Age. Keys count `data` and `binaryData` together (the API
/// requires their keys not to overlap, `ConfigMap` v1 reference).
pub(super) fn config_map_cells(cm: &ConfigMap, m: &Meta) -> Vec<Cell> {
    let keys = cm.data.as_ref().map_or(0, BTreeMap::len)
        + cm.binary_data.as_ref().map_or(0, BTreeMap::len);
    vec![
        name_cell(m),
        namespace_cell(m),
        Cell::Number(u64::try_from(keys).unwrap_or(u64::MAX)),
        age_cell(m),
    ]
}

fn cpu_spec(spec: &HorizontalPodAutoscaler) -> Option<&MetricSpec> {
    spec.spec.as_ref()?.metrics.as_ref()?.iter().find(|metric| {
        metric.type_ == "Resource" && metric.resource.as_ref().is_some_and(|r| r.name == "cpu")
    })
}

fn cpu_status(hpa: &HorizontalPodAutoscaler) -> Option<&MetricStatus> {
    hpa.status
        .as_ref()?
        .current_metrics
        .as_ref()?
        .iter()
        .find(|metric| {
            metric.type_ == "Resource" && metric.resource.as_ref().is_some_and(|r| r.name == "cpu")
        })
}

/// `CPU now / target` as a status, `41% / 70%`: `Ok` at or under the target, `Warn` over it.
/// Absent when the autoscaler has no CPU metric (`None`);
/// `Unknown` when it has one but the reading or the percentage is not there.
pub(super) fn hpa_cpu_cell(hpa: &HorizontalPodAutoscaler) -> Cell {
    let Some(metric) = cpu_spec(hpa) else {
        return Cell::None;
    };
    let target = metric.resource.as_ref().map(|r| &r.target);
    let Some(target) = target.filter(|t| t.type_ == "Utilization") else {
        return unknown("the CPU target is not a utilisation percentage");
    };
    let Some(wanted) = target.average_utilization else {
        return unknown("the CPU target has no percentage");
    };
    let now = cpu_status(hpa)
        .and_then(|s| s.resource.as_ref())
        .and_then(|r| r.current.average_utilization);
    match now {
        // Above the target the autoscaler is adding replicas: worth a look, not a failure.
        Some(now) => Cell::Status {
            tone: if now > wanted { Tone::Warn } else { Tone::Ok },
            label: format!("{now}% / {wanted}%"),
        },
        None => unknown("no CPU reading yet (is a metrics server running?)"),
    }
}

/// Autoscalers: Name, Namespace, Target, Min / max, Replicas, CPU now / target.
pub(super) fn hpa_cells(hpa: &HorizontalPodAutoscaler, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = hpa.spec.as_ref().ok_or("it has no spec")?;
    let target = &spec.scale_target_ref;
    // `minReplicas` "defaults to 1" (HorizontalPodAutoscaler v2 reference).
    let min = non_negative(spec.min_replicas, 1, "minReplicas")?;
    let max = non_negative(Some(spec.max_replicas), 0, "maxReplicas")?;
    let replicas = match hpa.status.as_ref() {
        None => unknown("the autoscaler has not reported status yet"),
        Some(status) => match status.current_replicas {
            Some(n) => Cell::Number(u64::from(non_negative(Some(n), 0, "currentReplicas")?)),
            None => unknown("the autoscaler has not reported the current replicas"),
        },
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        text(format!("{}/{}", target.kind, target.name)),
        text(format!("{min} / {max}")),
        replicas,
        hpa_cpu_cell(hpa),
    ])
}
