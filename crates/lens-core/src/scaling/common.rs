//! Types shared by the scaling views (Wave 11): how a tool's data was read, which workload a
//! scaler points at, exact quantities and the object helpers every parser uses.
//! Shapes follow the Kubernetes API reference for `autoscaling/v2` and the KEDA, VPA and
//! Karpenter CRD references (read 2026-11-30 where a test says so).

use crate::known::Known;
use crate::operators::OperatorPresence;
use crate::quantity::{QuantityError, parse_bytes, parse_cpu_millis};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What reading one scaling tool gave (rule A1): its data, or why there is none. Never an empty
/// list standing in for "not installed" or "forbidden".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolRead<T> {
    /// The data.
    Read(T),
    /// The CRD is not there.
    NotInstalled {
        /// The CRD that was looked for.
        crd: String,
    },
    /// The tool is there (or could not be looked up) but cannot be read.
    NotReadable {
        /// Why, in words for the user.
        reason: String,
    },
    /// The CRD serves no version this app parses.
    UnsupportedVersion {
        /// What it serves.
        served: Vec<String>,
        /// What the app parses.
        known: Vec<String>,
    },
}

impl<T> ToolRead<T> {
    /// The data, when it was read.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Read(value) => Some(value),
            Self::NotInstalled { .. }
            | Self::NotReadable { .. }
            | Self::UnsupportedVersion { .. } => None,
        }
    }

    /// Why there is no data; `None` when it was read.
    pub fn why_not(&self) -> Option<String> {
        match self {
            Self::Read(_) => None,
            Self::NotInstalled { crd } => Some(format!(
                "the CustomResourceDefinition {crd} is not installed on this cluster"
            )),
            Self::NotReadable { reason } => Some(reason.clone()),
            Self::UnsupportedVersion { served, known } => Some(format!(
                "the cluster serves versions {} but this app parses only {}",
                served.join(", "),
                known.join(", ")
            )),
        }
    }

    /// Whether the kind is absent (a CRD that is not installed).
    pub fn is_not_installed(&self) -> bool {
        match self {
            Self::NotInstalled { .. } => true,
            Self::Read(_) | Self::NotReadable { .. } | Self::UnsupportedVersion { .. } => false,
        }
    }

    /// Builds the answer from a presence verdict: `read` runs only when the tool is installed.
    pub fn from_presence(presence: OperatorPresence, read: impl FnOnce() -> T) -> Self {
        match presence {
            OperatorPresence::Installed { .. } => Self::Read(read()),
            OperatorPresence::NotInstalled { crd } => Self::NotInstalled { crd },
            OperatorPresence::NotReadable { reason } => Self::NotReadable { reason },
            OperatorPresence::UnsupportedVersion { served, known } => {
                Self::UnsupportedVersion { served, known }
            }
        }
    }

    /// Maps the data, keeping every other state.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> ToolRead<U> {
        match self {
            Self::Read(v) => ToolRead::Read(f(v)),
            Self::NotInstalled { crd } => ToolRead::NotInstalled { crd },
            Self::NotReadable { reason } => ToolRead::NotReadable { reason },
            Self::UnsupportedVersion { served, known } => {
                ToolRead::UnsupportedVersion { served, known }
            }
        }
    }
}

/// A kind of workload a scaler can point at. Closed (rule A3); any other `kind` is `Unsupported`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ScalableKind {
    /// `apps/v1` `Deployment`.
    Deployment,
    /// `apps/v1` `StatefulSet`.
    StatefulSet,
    /// `apps/v1` `ReplicaSet`.
    ReplicaSet,
    /// `argoproj.io/v1alpha1` `Rollout`.
    Rollout,
}

impl ScalableKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [
        Self::Deployment,
        Self::StatefulSet,
        Self::ReplicaSet,
        Self::Rollout,
    ];

    /// The `kind` field.
    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::Deployment => "Deployment",
            Self::StatefulSet => "StatefulSet",
            Self::ReplicaSet => "ReplicaSet",
            Self::Rollout => "Rollout",
        }
    }

    /// The API group (empty never: all four have one).
    pub const fn group(self) -> &'static str {
        match self {
            Self::Deployment | Self::StatefulSet | Self::ReplicaSet => "apps",
            Self::Rollout => "argoproj.io",
        }
    }

    /// The version the app writes through.
    pub const fn version(self) -> &'static str {
        match self {
            Self::Deployment | Self::StatefulSet | Self::ReplicaSet => "v1",
            Self::Rollout => "v1alpha1",
        }
    }

    /// The plural resource name.
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Deployment => "deployments",
            Self::StatefulSet => "statefulsets",
            Self::ReplicaSet => "replicasets",
            Self::Rollout => "rollouts",
        }
    }

    /// `group/version`.
    pub fn api_version(self) -> String {
        format!("{}/{}", self.group(), self.version())
    }

    /// The kind named by an `apiVersion` and `kind` pair, matching the group only (any version
    /// of the group names the same kind); anything else is unsupported.
    pub fn from_target(api_version: &str, kind: &str) -> Known<Self> {
        let group = api_version.split_once('/').map_or("", |(g, _)| g);
        match Self::ALL
            .into_iter()
            .find(|k| k.kind_name() == kind && k.group() == group)
        {
            Some(found) => Known::Value(found),
            None => Known::Unsupported {
                reason: format!("unsupported scale target {kind} ({api_version})"),
            },
        }
    }
}

/// One workload: kind, namespace and name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorkloadRef {
    /// The kind.
    pub kind: ScalableKind,
    /// The namespace.
    pub namespace: String,
    /// The name.
    pub name: String,
}

/// A scaler's raw target (`spec.scaleTargetRef` or `spec.targetRef`), verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetRef {
    /// `apiVersion` (KEDA defaults it to `apps/v1`, applied in the parser, never here).
    pub api_version: String,
    /// `kind`.
    pub kind: String,
    /// `name`.
    pub name: String,
}

impl TargetRef {
    /// The workload this points at, in `namespace` (scalers and workloads share a namespace).
    pub fn workload(&self, namespace: &str) -> Known<WorkloadRef> {
        match ScalableKind::from_target(&self.api_version, &self.kind) {
            Known::Value(kind) => Known::Value(WorkloadRef {
                kind,
                namespace: namespace.to_owned(),
                name: self.name.clone(),
            }),
            Known::Unsupported { reason } => Known::Unsupported { reason },
        }
    }

    /// Whether this points at `workload` (same kind, name; the namespace is the scaler's).
    pub fn points_at(&self, scaler_namespace: &str, workload: &WorkloadRef) -> bool {
        matches!(self.workload(scaler_namespace), Known::Value(w) if &w == workload)
    }
}

/// One `metadata.ownerReferences` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerLink {
    /// `apiVersion`.
    pub api_version: String,
    /// `kind`.
    pub kind: String,
    /// `name`.
    pub name: String,
    /// `controller`.
    pub controller: bool,
}

/// An exact quantity: CPU as millicores, memory and storage as bytes, anything else (nodes,
/// pods, GPUs) as a whole count. Never a float (rule A8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Amount {
    /// `cpu`, in millicores.
    Cpu(u64),
    /// `memory`, `ephemeral-storage`, `storage`, in bytes.
    Bytes(u64),
    /// Any other resource, rounded up to a whole number.
    Count(u64),
}

impl Amount {
    /// Parses `text` as the unit `resource` is counted in.
    ///
    /// # Errors
    ///
    /// [`QuantityError`] when the text is not an exact quantity.
    pub fn parse(resource: &str, text: &str) -> Result<Self, QuantityError> {
        match resource {
            "cpu" => parse_cpu_millis(text).map(Self::Cpu),
            "memory" | "ephemeral-storage" | "storage" => parse_bytes(text).map(Self::Bytes),
            _ => parse_bytes(text).map(Self::Count),
        }
    }

    /// The integer in its own unit.
    pub const fn raw(self) -> u64 {
        match self {
            Self::Cpu(n) | Self::Bytes(n) | Self::Count(n) => n,
        }
    }

    /// Whether `self` has reached `limit`; `None` when the two are not in the same unit.
    pub fn reaches(self, limit: Self) -> Option<bool> {
        match (self, limit) {
            (Self::Cpu(a), Self::Cpu(b))
            | (Self::Bytes(a), Self::Bytes(b))
            | (Self::Count(a), Self::Count(b)) => Some(a >= b),
            (Self::Cpu(_) | Self::Bytes(_) | Self::Count(_), _) => None,
        }
    }

    /// Display text with integers only: `250m`, `4`, `64Gi`, `1800Mi`, `1536Ki`, `17B`.
    pub fn display(self) -> String {
        match self {
            Self::Cpu(m) if m % 1000 == 0 => format!("{}", m / 1000),
            Self::Cpu(m) => format!("{m}m"),
            Self::Count(n) => format!("{n}"),
            Self::Bytes(b) => bytes_text(b),
        }
    }
}

fn bytes_text(b: u64) -> String {
    for (unit, size) in [("Gi", 1_u64 << 30), ("Mi", 1 << 20), ("Ki", 1 << 10)] {
        if b >= size && b.is_multiple_of(size) {
            return format!("{}{unit}", b / size);
        }
    }
    format!("{b}")
}

/// An exact HPA quantity in milli-units (`250m` is 250, `3` is 3000), as `Quantity.MilliValue()`
/// gives (rounded up).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Milli(pub u64);

impl Milli {
    /// Parses any Kubernetes quantity into milli-units.
    ///
    /// # Errors
    ///
    /// [`QuantityError`] when the text is not an exact non-negative quantity.
    pub fn parse(text: &str) -> Result<Self, QuantityError> {
        parse_cpu_millis(text).map(Self)
    }

    /// `3` for 3000, `250m` for 250, `1500m` for 1500 (whole units without a suffix).
    pub fn display(self) -> String {
        if self.0.is_multiple_of(1000) {
            format!("{}", self.0 / 1000)
        } else {
            format!("{}m", self.0)
        }
    }
}

// ----- JSON helpers shared by the parsers (every one answers `Err(reason)`, never guesses) -----

pub(crate) fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(crate) fn path<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().try_fold(v, |acc, k| acc.get(*k))
}

pub(crate) fn count(v: &Value, keys: &[&str]) -> Result<Option<u32>, String> {
    match path(v, keys) {
        None | Some(Value::Null) => Ok(None),
        Some(n) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("{} is not a whole replica count", keys.join("."))),
    }
}

pub(crate) fn string_map(v: Option<&Value>) -> std::collections::BTreeMap<String, String> {
    v.and_then(Value::as_object).map_or_default(|m| {
        m.iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
            .collect()
    })
}

pub(crate) fn owners(meta: &Value) -> Vec<OwnerLink> {
    meta.get("ownerReferences")
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|o| OwnerLink {
                    api_version: text(o, "apiVersion").unwrap_or("").to_owned(),
                    kind: text(o, "kind").unwrap_or("").to_owned(),
                    name: text(o, "name").unwrap_or("").to_owned(),
                    controller: o
                        .get("controller")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
                .collect()
        })
}

/// `metadata.name`, `metadata.namespace` and `metadata.resourceVersion` of an object.
pub(crate) struct Meta {
    pub namespace: Option<String>,
    pub name: String,
    pub resource_version: String,
    pub labels: std::collections::BTreeMap<String, String>,
    pub annotations: std::collections::BTreeMap<String, String>,
    pub owners: Vec<OwnerLink>,
}

impl Meta {
    pub(crate) fn of(v: &Value, kind: &str) -> Result<Self, String> {
        let meta = v
            .get("metadata")
            .ok_or_else(|| format!("{kind} has no metadata"))?;
        let name = text(meta, "name")
            .filter(|n| !n.is_empty())
            .ok_or_else(|| format!("{kind} has no name"))?
            .to_owned();
        let resource_version = text(meta, "resourceVersion")
            .filter(|n| !n.is_empty())
            .ok_or_else(|| {
                format!("{kind} {name} has no resource version, so a change cannot be bound to it")
            })?
            .to_owned();
        Ok(Self {
            namespace: text(meta, "namespace")
                .filter(|n| !n.is_empty())
                .map(str::to_owned),
            name,
            resource_version,
            labels: string_map(meta.get("labels")),
            annotations: string_map(meta.get("annotations")),
            owners: owners(meta),
        })
    }
}
