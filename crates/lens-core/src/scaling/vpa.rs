//! `VerticalPodAutoscaler` (`autoscaling.k8s.io/v1`) view types and parser (Wave 11, 11a).
//! Ranges are exact (millicores, bytes). An absent CRD is `ToolRead::NotInstalled`.

use super::common::{Amount, Meta, TargetRef, path, text};
use crate::CondState;
use crate::known::{Known, closed_enum};
use serde::{Deserialize, Serialize};
use serde_json::Value;

closed_enum! {
    /// `spec.updatePolicy.updateMode`.
    VpaUpdateMode {
        /// `Off`: recommendations only.
        Off = "Off",
        /// `Initial`: requests are set when a pod is created.
        Initial = "Initial",
        /// `Recreate`: pods are evicted to apply new requests.
        Recreate = "Recreate",
        /// `Auto`: the updater chooses (deprecated alias in current VPA).
        Auto = "Auto",
        /// `InPlaceOrRecreate`: resized in place when possible.
        InPlaceOrRecreate = "InPlaceOrRecreate",
    }
}

closed_enum! {
    /// `resourcePolicy.containerPolicies[].mode`.
    VpaContainerMode {
        /// `Auto`: the container's requests are managed.
        Auto = "Auto",
        /// `Off`: the container is left alone.
        Off = "Off",
    }
}

/// Lower bound, target and upper bound of one resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VpaRange {
    /// `lowerBound`.
    pub lower: Option<Amount>,
    /// `target`.
    pub target: Option<Amount>,
    /// `upperBound`.
    pub upper: Option<Amount>,
}

/// One container's policy and recommendation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpaContainer {
    /// The container name (`*` is the policy for every container).
    pub name: String,
    /// `containerPolicies[].mode`; `None` when the policy does not set it.
    pub mode: Option<Known<VpaContainerMode>>,
    /// CPU range from `status.recommendation`; `None` when no recommendation names it.
    pub cpu: Option<VpaRange>,
    /// Memory range.
    pub memory: Option<VpaRange>,
}

/// One VPA condition (`RecommendationProvided`, `LowConfidence`, `NoPodsMatched`,
/// `FetchingHistory`): type verbatim, status closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpaCondition {
    /// The type.
    pub kind: String,
    /// The status.
    pub status: Known<CondState>,
    /// Reason, verbatim.
    pub reason: String,
    /// Message, verbatim.
    pub message: String,
}

/// One VPA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpaDetail {
    /// Namespace.
    pub namespace: String,
    /// Name.
    pub name: String,
    /// Version.
    pub resource_version: String,
    /// `spec.targetRef`.
    pub target: TargetRef,
    /// `spec.updatePolicy.updateMode`; `None` when unset (the VPA docs call that `Auto`, not
    /// applied here).
    pub update_mode: Option<Known<VpaUpdateMode>>,
    /// Containers, policy and recommendation joined by `containerName`.
    pub containers: Vec<VpaContainer>,
    /// `status.conditions`.
    pub conditions: Vec<VpaCondition>,
}

fn range(rec: &Value, key: &str, resource: &str) -> Result<VpaRange, String> {
    let get = |which: &str| -> Result<Option<Amount>, String> {
        match path(rec, &[which, resource]).and_then(Value::as_str) {
            None => Ok(None),
            Some(t) => Amount::parse(resource, t)
                .map(Some)
                .map_err(|e| format!("{key} {which} {resource} '{t}': {e}")),
        }
    };
    Ok(VpaRange {
        lower: get("lowerBound")?,
        target: get("target")?,
        upper: get("upperBound")?,
    })
}

fn has(rec: &Value, resource: &str) -> bool {
    ["lowerBound", "target", "upperBound"]
        .iter()
        .any(|k| path(rec, &[k, resource]).is_some())
}

/// Parses a VPA from the object's JSON.
///
/// # Errors
///
/// A reason when a name, version, quantity or the target is missing or malformed.
pub fn parse_vpa(v: &Value) -> Result<VpaDetail, String> {
    let meta = Meta::of(v, "VerticalPodAutoscaler")?;
    let namespace = meta
        .namespace
        .ok_or("VerticalPodAutoscaler has no namespace")?;
    let t = path(v, &["spec", "targetRef"]).ok_or("VPA has no spec.targetRef")?;
    let target = TargetRef {
        api_version: text(t, "apiVersion").unwrap_or("").to_owned(),
        kind: text(t, "kind").unwrap_or("").to_owned(),
        name: text(t, "name").unwrap_or("").to_owned(),
    };
    let update_mode = path(v, &["spec", "updatePolicy", "updateMode"])
        .and_then(Value::as_str)
        .map(|m| VpaUpdateMode::parse("updateMode", m));
    let mut containers: Vec<VpaContainer> = Vec::new();
    let policies = path(v, &["spec", "resourcePolicy", "containerPolicies"])
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for p in &policies {
        let name = text(p, "containerName").unwrap_or("*").to_owned();
        containers.push(VpaContainer {
            name,
            mode: text(p, "mode").map(|m| VpaContainerMode::parse("container mode", m)),
            cpu: None,
            memory: None,
        });
    }
    let recs = path(v, &["status", "recommendation", "containerRecommendations"])
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for rec in &recs {
        let name = text(rec, "containerName").unwrap_or("").to_owned();
        let cpu = has(rec, "cpu")
            .then(|| range(rec, &name, "cpu"))
            .transpose()?;
        let memory = has(rec, "memory")
            .then(|| range(rec, &name, "memory"))
            .transpose()?;
        match containers.iter_mut().find(|c| c.name == name) {
            Some(c) => {
                c.cpu = cpu;
                c.memory = memory;
            }
            None => containers.push(VpaContainer {
                name,
                mode: None,
                cpu,
                memory,
            }),
        }
    }
    let conditions = path(v, &["status", "conditions"])
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|c| VpaCondition {
                    kind: text(c, "type").unwrap_or("").to_owned(),
                    status: CondState::parse("condition status", text(c, "status").unwrap_or("")),
                    reason: text(c, "reason").unwrap_or("").to_owned(),
                    message: text(c, "message").unwrap_or("").to_owned(),
                })
                .collect()
        });
    Ok(VpaDetail {
        namespace,
        name: meta.name,
        resource_version: meta.resource_version,
        target,
        update_mode,
        containers,
        conditions,
    })
}
