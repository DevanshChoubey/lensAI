//! Rows for Volume claims, Volumes and Storage classes.

use super::common::{Meta, name_cell, namespace_cell, status_cell, text, text_or_none, unknown};
use kubecortex_core::{Cell, Tone};
use kubecortex_kube::k8s_openapi::api::core::v1::{PersistentVolume, PersistentVolumeClaim};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use std::collections::BTreeMap;

/// The phase of a claim or volume as a status cell. Bound is ok, Pending and Released are
/// warnings, Failed and Lost are bad, Available is idle; any other word is idle, shown as is.
fn phase_cell(phase: Option<&str>) -> Cell {
    match phase {
        None => unknown("the phase is not reported yet"),
        Some(p) => {
            let tone = match p {
                "Bound" => Tone::Ok,
                "Pending" | "Released" => Tone::Warn,
                "Failed" | "Lost" => Tone::Bad,
                _ => Tone::Idle,
            };
            status_cell(tone, p)
        }
    }
}

fn storage(quantities: Option<&BTreeMap<String, Quantity>>) -> Cell {
    quantities
        .and_then(|q| q.get("storage"))
        .map_or(Cell::None, |q| text(q.0.clone()))
}

/// Volume claims: Name, Namespace, Status, Volume, Capacity, Class.
pub(super) fn pvc_cells(pvc: &PersistentVolumeClaim, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = pvc.spec.as_ref().ok_or("it has no spec")?;
    let status = pvc.status.as_ref();
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        phase_cell(status.and_then(|s| s.phase.as_deref())),
        text_or_none(spec.volume_name.as_deref()),
        storage(status.and_then(|s| s.capacity.as_ref())),
        text_or_none(spec.storage_class_name.as_deref()),
    ])
}

/// An access mode abbreviated as `kubectl` does (RWO, ROX, RWX, RWOP); any other value is shown
/// as the server sent it.
pub(super) fn access_mode(mode: &str) -> &str {
    match mode {
        "ReadWriteOnce" => "RWO",
        "ReadOnlyMany" => "ROX",
        "ReadWriteMany" => "RWX",
        "ReadWriteOncePod" => "RWOP",
        other => other,
    }
}

/// Volumes: Name, Capacity, Access, Reclaim, Status, Claim.
pub(super) fn pv_cells(pv: &PersistentVolume, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = pv.spec.as_ref().ok_or("it has no spec")?;
    let modes = spec
        .access_modes
        .iter()
        .flatten()
        .map(|mode| access_mode(mode))
        .collect::<Vec<_>>()
        .join(", ");
    let claim = spec.claim_ref.as_ref().and_then(|c| {
        let name = c.name.as_deref()?;
        Some(match c.namespace.as_deref() {
            Some(ns) => format!("{ns}/{name}"),
            None => name.to_owned(),
        })
    });
    Ok(vec![
        name_cell(m),
        storage(spec.capacity.as_ref()),
        text_or_none(Some(&modes)),
        text_or_none(spec.persistent_volume_reclaim_policy.as_deref()),
        phase_cell(pv.status.as_ref().and_then(|s| s.phase.as_deref())),
        text_or_none(claim.as_deref()),
    ])
}

/// Whether a storage class is the cluster default: the annotation is the string `true`.
pub(super) fn is_default_class(class: &StorageClass) -> bool {
    class.metadata.annotations.as_ref().is_some_and(|a| {
        [
            "storageclass.kubernetes.io/is-default-class",
            "storageclass.beta.kubernetes.io/is-default-class",
        ]
        .iter()
        .any(|key| a.get(*key).is_some_and(|v| v == "true"))
    })
}

/// Storage classes: Name, Provisioner, Reclaim, Binding, Default. The reclaim policy defaults to
/// Delete and the binding mode to Immediate (`StorageClass` v1 reference).
pub(super) fn storage_class_cells(class: &StorageClass, m: &Meta) -> Vec<Cell> {
    vec![
        name_cell(m),
        text(class.provisioner.clone()),
        text(class.reclaim_policy.as_deref().unwrap_or("Delete")),
        text(class.volume_binding_mode.as_deref().unwrap_or("Immediate")),
        text(if is_default_class(class) { "Yes" } else { "No" }),
    ]
}
