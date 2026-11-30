//! Karpenter (`karpenter.sh/v1`) view types and parsers: `NodePool` limits against usage,
//! `NodeClaims` with their conditions, and the do-not-disrupt mark (Wave 11, 11b).

use super::common::{Amount, Meta, OwnerLink, path, text};
use crate::CondState;
use crate::known::Known;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The annotation that asks Karpenter not to disrupt a node (or the node of a pod).
pub const DO_NOT_DISRUPT: &str = "karpenter.sh/do-not-disrupt";
/// The `NodeClaim` label naming its `NodePool`.
pub const NODEPOOL_LABEL: &str = "karpenter.sh/nodepool";

/// Whether an object is protected from voluntary disruption.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protection {
    /// `karpenter.sh/do-not-disrupt: "true"`.
    Protected,
    /// The annotation is absent.
    NotProtected,
    /// Any other value (the Karpenter docs also give pods a duration form).
    Unsupported {
        /// What was not understood.
        reason: String,
    },
}

impl Protection {
    /// Reads the annotation.
    pub fn of(annotations: &BTreeMap<String, String>) -> Self {
        match annotations.get(DO_NOT_DISRUPT).map(String::as_str) {
            None => Self::NotProtected,
            Some("true") => Self::Protected,
            Some(other) => Self::Unsupported {
                reason: format!(
                    "{DO_NOT_DISRUPT} is '{other}'; this app understands only 'true' (protected) or no annotation"
                ),
            },
        }
    }
}

/// One `spec.limits` entry against `status.resources`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolLimit {
    /// The resource name (`cpu`, `memory`, `nodes`, ...).
    pub resource: String,
    /// The limit.
    pub limit: Amount,
    /// Usage from `status.resources`; `None` when the status does not report it.
    pub used: Option<Amount>,
}

impl PoolLimit {
    /// Whether usage has reached the limit (derived: Karpenter does not provision past a
    /// `NodePool` limit). `None` when usage is not reported.
    pub fn at_limit(&self) -> Option<bool> {
        self.used.and_then(|u| u.reaches(self.limit))
    }
}

/// A condition of a `NodePool` or `NodeClaim`: type verbatim, status closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KarpCondition {
    /// The type (`Ready`, `Launched`, `Registered`, `Initialized`, ...).
    pub kind: String,
    /// The status.
    pub status: Known<CondState>,
    /// Reason, verbatim.
    pub reason: String,
    /// Message, verbatim.
    pub message: String,
}

/// `spec.template.spec.nodeClassRef`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeClassRef {
    /// `group`.
    pub group: String,
    /// `kind`.
    pub kind: String,
    /// `name`.
    pub name: String,
}

/// One `NodePool`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodePool {
    /// Name (cluster-scoped).
    pub name: String,
    /// Version.
    pub resource_version: String,
    /// Limits against usage, sorted by resource.
    pub limits: Vec<PoolLimit>,
    /// `spec.disruption.consolidationPolicy`, verbatim.
    pub consolidation_policy: Option<String>,
    /// `spec.disruption.consolidateAfter`, verbatim.
    pub consolidate_after: Option<String>,
    /// `spec.template.spec.expireAfter`, verbatim.
    pub expire_after: Option<String>,
    /// `spec.template.spec.taints` as `key=value:effect`.
    pub taints: Vec<String>,
    /// `spec.template.spec.nodeClassRef`.
    pub node_class: Option<NodeClassRef>,
    /// `status.conditions`.
    pub conditions: Vec<KarpCondition>,
}

impl NodePool {
    /// The resources whose usage has reached their limit.
    pub fn at_limit(&self) -> Vec<&PoolLimit> {
        self.limits
            .iter()
            .filter(|l| l.at_limit() == Some(true))
            .collect()
    }
}

/// Where a `NodeClaim` is in its life, from its conditions (derived from the Karpenter `NodeClaim`
/// docs: a claim is launched, then registered as a node, then initialised, then Ready).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeClaimStage {
    /// `Ready` is `True`.
    Ready,
    /// `Launched` is not `True`: the instance is not up.
    Launching,
    /// Launched, but `Registered` is not `True`.
    Registering,
    /// Registered, but `Initialized` is not `True`.
    Initializing,
    /// Launched, registered and initialised, but `Ready` is not `True`.
    NotReady,
}

/// One `NodeClaim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeClaim {
    /// Name (cluster-scoped).
    pub name: String,
    /// Version.
    pub resource_version: String,
    /// The label `karpenter.sh/nodepool`.
    pub nodepool_label: Option<String>,
    /// `metadata.ownerReferences`.
    pub owners: Vec<OwnerLink>,
    /// `status.nodeName`.
    pub node_name: Option<String>,
    /// `status.providerID`.
    pub provider_id: Option<String>,
    /// The label `node.kubernetes.io/instance-type`.
    pub instance_type: Option<String>,
    /// `status.capacity`, sorted by resource.
    pub capacity: Vec<(String, Amount)>,
    /// `status.conditions`.
    pub conditions: Vec<KarpCondition>,
    /// The do-not-disrupt mark on the `NodeClaim` itself.
    pub protection: Protection,
}

impl NodeClaim {
    /// The condition of type `kind`.
    pub fn condition(&self, kind: &str) -> Option<&KarpCondition> {
        self.conditions.iter().find(|c| c.kind == kind)
    }

    /// The stage; unsupported when a condition used for it has a status the app does not know.
    pub fn stage(&self) -> Known<NodeClaimStage> {
        let status = |k: &str| self.condition(k).map(|c| c.status.clone());
        let is_true = |k: &str| -> Result<bool, String> {
            match status(k) {
                Some(Known::Value(CondState::True)) => Ok(true),
                None | Some(Known::Value(CondState::False | CondState::Unknown)) => Ok(false),
                Some(Known::Unsupported { reason }) => Err(format!("{k}: {reason}")),
            }
        };
        let stage = || -> Result<NodeClaimStage, String> {
            if is_true("Ready")? {
                return Ok(NodeClaimStage::Ready);
            }
            if !is_true("Launched")? {
                return Ok(NodeClaimStage::Launching);
            }
            if !is_true("Registered")? {
                return Ok(NodeClaimStage::Registering);
            }
            if !is_true("Initialized")? {
                return Ok(NodeClaimStage::Initializing);
            }
            Ok(NodeClaimStage::NotReady)
        };
        match stage() {
            Ok(s) => Known::Value(s),
            Err(reason) => Known::Unsupported { reason },
        }
    }
}

fn conditions(v: &Value) -> Vec<KarpCondition> {
    path(v, &["status", "conditions"])
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|c| KarpCondition {
                    kind: text(c, "type").unwrap_or("").to_owned(),
                    status: CondState::parse("condition status", text(c, "status").unwrap_or("")),
                    reason: text(c, "reason").unwrap_or("").to_owned(),
                    message: text(c, "message").unwrap_or("").to_owned(),
                })
                .collect()
        })
}

fn amounts(map: Option<&Value>, what: &str) -> Result<BTreeMap<String, Amount>, String> {
    let mut out = BTreeMap::new();
    for (k, v) in map.and_then(Value::as_object).into_iter().flatten() {
        let t = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
                return Err(format!("{what} {k} is not a quantity"));
            }
        };
        let a = Amount::parse(k, &t).map_err(|e| format!("{what} {k} '{t}': {e}"))?;
        out.insert(k.clone(), a);
    }
    Ok(out)
}

/// Parses a `NodePool`.
///
/// # Errors
///
/// A reason when the name, version or a quantity is missing or malformed.
pub fn parse_node_pool(v: &Value) -> Result<NodePool, String> {
    let meta = Meta::of(v, "NodePool")?;
    let limits = amounts(path(v, &["spec", "limits"]), "limit")?;
    let used = amounts(path(v, &["status", "resources"]), "usage")?;
    let limits = limits
        .into_iter()
        .map(|(resource, limit)| PoolLimit {
            used: used.get(&resource).copied(),
            resource,
            limit,
        })
        .collect();
    let s = |keys: &[&str]| path(v, keys).and_then(Value::as_str).map(str::to_owned);
    let taints = path(v, &["spec", "template", "spec", "taints"])
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|t| {
                    format!(
                        "{}={}:{}",
                        text(t, "key").unwrap_or(""),
                        text(t, "value").unwrap_or(""),
                        text(t, "effect").unwrap_or("")
                    )
                })
                .collect()
        });
    let node_class = path(v, &["spec", "template", "spec", "nodeClassRef"]).map(|r| NodeClassRef {
        group: text(r, "group").unwrap_or("").to_owned(),
        kind: text(r, "kind").unwrap_or("").to_owned(),
        name: text(r, "name").unwrap_or("").to_owned(),
    });
    Ok(NodePool {
        name: meta.name,
        resource_version: meta.resource_version,
        limits,
        consolidation_policy: s(&["spec", "disruption", "consolidationPolicy"]),
        consolidate_after: s(&["spec", "disruption", "consolidateAfter"]),
        expire_after: s(&["spec", "template", "spec", "expireAfter"]),
        taints,
        node_class,
        conditions: conditions(v),
    })
}

/// Parses a `NodeClaim`.
///
/// # Errors
///
/// A reason when the name, version or a quantity is missing or malformed.
pub fn parse_node_claim(v: &Value) -> Result<NodeClaim, String> {
    let meta = Meta::of(v, "NodeClaim")?;
    let s = |k: &str| {
        path(v, &["status", k])
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Ok(NodeClaim {
        nodepool_label: meta.labels.get(NODEPOOL_LABEL).cloned(),
        instance_type: meta.labels.get("node.kubernetes.io/instance-type").cloned(),
        protection: Protection::of(&meta.annotations),
        node_name: s("nodeName").filter(|n| !n.is_empty()),
        provider_id: s("providerID").filter(|n| !n.is_empty()),
        capacity: amounts(path(v, &["status", "capacity"]), "capacity")?
            .into_iter()
            .collect(),
        conditions: conditions(v),
        name: meta.name,
        resource_version: meta.resource_version,
        owners: meta.owners,
    })
}
