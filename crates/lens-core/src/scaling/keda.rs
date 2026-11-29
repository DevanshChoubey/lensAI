//! KEDA (`keda.sh/v1alpha1`) view types and parsers: `ScaledObject`, `TriggerAuthentication` and
//! `ClusterTriggerAuthentication` (Wave 11, 11b). Names and keys only: no trigger metadata value
//! and no Secret value is ever carried (rule D7).

use super::common::{Meta, OwnerLink, TargetRef, count, path, text};
use crate::CondState;
use crate::known::{Known, closed_enum};
use crate::operators::{ManagedBy, managed_by};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The annotation that pauses a `ScaledObject` (`"true"` pauses, `"false"` resumes).
pub const KEDA_PAUSED: &str = "autoscaling.keda.sh/paused";
/// The annotation that scales to a count and then pauses.
pub const KEDA_PAUSED_REPLICAS: &str = "autoscaling.keda.sh/paused-replicas";

/// Whether a `ScaledObject` is paused, from its annotations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KedaPause {
    /// Neither annotation is set (or `paused` is `"false"`).
    Running,
    /// `autoscaling.keda.sh/paused: "true"`.
    Paused,
    /// `autoscaling.keda.sh/paused-replicas: "N"`.
    PausedAtReplicas {
        /// N.
        replicas: u32,
    },
    /// A value or combination the app does not understand.
    Unsupported {
        /// What was not understood.
        reason: String,
    },
}

impl KedaPause {
    /// Reads the two annotations.
    pub fn of(annotations: &std::collections::BTreeMap<String, String>) -> Self {
        let paused = annotations.get(KEDA_PAUSED).map(String::as_str);
        let replicas = annotations.get(KEDA_PAUSED_REPLICAS).map(String::as_str);
        match (paused, replicas) {
            (None | Some("false"), None) => Self::Running,
            (Some("true"), None) => Self::Paused,
            (None, Some(n)) => match n.parse::<u32>() {
                Ok(replicas) => Self::PausedAtReplicas { replicas },
                Err(_) => Self::Unsupported {
                    reason: format!("{KEDA_PAUSED_REPLICAS} is '{n}', not a whole number"),
                },
            },
            (Some(p), None) => Self::Unsupported {
                reason: format!("{KEDA_PAUSED} is '{p}', not 'true' or 'false'"),
            },
            (Some(_), Some(_)) => Self::Unsupported {
                reason: format!("both {KEDA_PAUSED} and {KEDA_PAUSED_REPLICAS} are set"),
            },
        }
    }

    /// Whether KEDA is asked not to scale.
    pub fn is_paused(&self) -> bool {
        match self {
            Self::Paused | Self::PausedAtReplicas { .. } => true,
            Self::Running | Self::Unsupported { .. } => false,
        }
    }
}

closed_enum! {
    /// `authenticationRef.kind`.
    AuthKind {
        /// `TriggerAuthentication` (namespaced; the default).
        TriggerAuthentication = "TriggerAuthentication",
        /// `ClusterTriggerAuthentication`.
        ClusterTriggerAuthentication = "ClusterTriggerAuthentication",
    }
}

/// A trigger's `authenticationRef`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRef {
    /// The kind.
    pub kind: Known<AuthKind>,
    /// The name.
    pub name: String,
}

/// One trigger. `metadata_keys` are key names only, sorted: values are not read (rule D7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KedaTrigger {
    /// `type`, for example `rabbitmq`, `cron`, `prometheus` (open: KEDA has many scalers).
    pub kind: String,
    /// `name`, when set.
    pub name: Option<String>,
    /// `metricType`, verbatim.
    pub metric_type: Option<String>,
    /// The `metadata` keys.
    pub metadata_keys: Vec<String>,
    /// `authenticationRef`.
    pub auth: Option<AuthRef>,
}

closed_enum! {
    /// `status.health[].status`.
    MetricHealthStatus {
        /// `Happy`.
        Happy = "Happy",
        /// `Failing`.
        Failing = "Failing",
    }
}

/// One `status.health` entry, keyed by KEDA's external metric name. KEDA does not name the
/// trigger on it, so the app does not pair it with a trigger (no link by name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricHealth {
    /// The external metric name.
    pub metric_name: String,
    /// `numberOfFailures`.
    pub failures: Option<u32>,
    /// `status`.
    pub status: Known<MetricHealthStatus>,
}

/// One `ScaledObject` condition: type verbatim (`Ready`, `Active`, `Fallback`, `Paused`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KedaCondition {
    /// The type.
    pub kind: String,
    /// The status.
    pub status: Known<CondState>,
    /// Reason, verbatim.
    pub reason: String,
    /// Message, verbatim.
    pub message: String,
}

/// One `ScaledObject`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaledObject {
    /// Namespace.
    pub namespace: String,
    /// Name.
    pub name: String,
    /// Version a pause or resume binds to.
    pub resource_version: String,
    /// `spec.scaleTargetRef` with KEDA's documented defaults applied (`apps/v1`, `Deployment`).
    pub target: TargetRef,
    /// `spec.minReplicaCount`.
    pub min_replicas: Option<u32>,
    /// `spec.maxReplicaCount`.
    pub max_replicas: Option<u32>,
    /// `spec.triggers`.
    pub triggers: Vec<KedaTrigger>,
    /// The pause state from the annotations.
    pub pause: KedaPause,
    /// `status.hpaName`.
    pub hpa_name: Option<String>,
    /// `status.externalMetricNames`.
    pub external_metric_names: Vec<String>,
    /// `status.health`, sorted by metric name.
    pub health: Vec<MetricHealth>,
    /// `status.conditions`.
    pub conditions: Vec<KedaCondition>,
    /// Who manages the object (labels and annotations).
    pub managed_by: ManagedBy,
    /// `metadata.ownerReferences`.
    pub owners: Vec<OwnerLink>,
}

impl ScaledObject {
    /// The condition of type `kind`.
    pub fn condition(&self, kind: &str) -> Option<&KedaCondition> {
        self.conditions.iter().find(|c| c.kind == kind)
    }
}

fn conditions(v: &Value) -> Vec<KedaCondition> {
    path(v, &["status", "conditions"])
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|c| KedaCondition {
                    kind: text(c, "type").unwrap_or("").to_owned(),
                    status: CondState::parse("condition status", text(c, "status").unwrap_or("")),
                    reason: text(c, "reason").unwrap_or("").to_owned(),
                    message: text(c, "message").unwrap_or("").to_owned(),
                })
                .collect()
        })
}

fn trigger(t: &Value) -> KedaTrigger {
    let mut keys: Vec<String> = t
        .get("metadata")
        .and_then(Value::as_object)
        .map_or_default(|m| m.keys().cloned().collect());
    keys.sort();
    KedaTrigger {
        kind: text(t, "type").unwrap_or("").to_owned(),
        name: text(t, "name").map(str::to_owned),
        metric_type: text(t, "metricType").map(str::to_owned),
        metadata_keys: keys,
        auth: t.get("authenticationRef").map(|a| AuthRef {
            kind: AuthKind::parse(
                "authenticationRef.kind",
                text(a, "kind").unwrap_or("TriggerAuthentication"),
            ),
            name: text(a, "name").unwrap_or("").to_owned(),
        }),
    }
}

/// Parses a `ScaledObject`.
///
/// # Errors
///
/// A reason when the name, version, target or a count is missing or malformed.
pub fn parse_scaled_object(v: &Value) -> Result<ScaledObject, String> {
    let meta = Meta::of(v, "ScaledObject")?;
    let namespace = meta
        .namespace
        .clone()
        .ok_or("ScaledObject has no namespace")?;
    let r =
        path(v, &["spec", "scaleTargetRef"]).ok_or("ScaledObject has no spec.scaleTargetRef")?;
    let target = TargetRef {
        api_version: text(r, "apiVersion").unwrap_or("apps/v1").to_owned(),
        kind: text(r, "kind").unwrap_or("Deployment").to_owned(),
        name: text(r, "name").unwrap_or("").to_owned(),
    };
    let triggers = path(v, &["spec", "triggers"])
        .and_then(Value::as_array)
        .map_or_default(|a| a.iter().map(trigger).collect());
    let mut health: Vec<MetricHealth> = path(v, &["status", "health"])
        .and_then(Value::as_object)
        .map_or_default(|m| {
            m.iter()
                .map(|(k, h)| MetricHealth {
                    metric_name: k.clone(),
                    failures: h
                        .get("numberOfFailures")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok()),
                    status: MetricHealthStatus::parse(
                        "health status",
                        text(h, "status").unwrap_or(""),
                    ),
                })
                .collect()
        });
    health.sort_by(|a, b| a.metric_name.cmp(&b.metric_name));
    let external_metric_names = path(v, &["status", "externalMetricNames"])
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        });
    Ok(ScaledObject {
        namespace,
        name: meta.name.clone(),
        resource_version: meta.resource_version.clone(),
        target,
        min_replicas: count(v, &["spec", "minReplicaCount"])?,
        max_replicas: count(v, &["spec", "maxReplicaCount"])?,
        triggers,
        pause: KedaPause::of(&meta.annotations),
        hpa_name: text(v.get("status").unwrap_or(&Value::Null), "hpaName").map(str::to_owned),
        external_metric_names,
        health,
        conditions: conditions(v),
        managed_by: managed_by(&meta.labels, &meta.annotations, None),
        owners: meta.owners,
    })
}

/// One place a `TriggerAuthentication` gets a value from. Names and keys only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthSource {
    /// `secretTargetRef`: a Secret and a key in it.
    Secret {
        /// The trigger parameter it fills.
        parameter: String,
        /// The Secret's name.
        secret: String,
        /// The key in the Secret.
        key: String,
    },
    /// `configMapTargetRef`.
    ConfigMap {
        /// The trigger parameter it fills.
        parameter: String,
        /// The `ConfigMap`'s name.
        name: String,
        /// The key.
        key: String,
    },
    /// `env`: an environment variable of the target's container.
    Env {
        /// The trigger parameter it fills.
        parameter: String,
        /// The variable's name.
        env_name: String,
    },
    /// `podIdentity.provider`.
    PodIdentity {
        /// The provider, verbatim.
        provider: String,
    },
    /// Any other `spec` field (a vault, a cloud secret manager): named, not read.
    Other {
        /// The `spec` field's name.
        field: String,
    },
}

/// A `TriggerAuthentication` or `ClusterTriggerAuthentication`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerAuth {
    /// Which of the two kinds.
    pub kind: AuthKind,
    /// Namespace; `None` for the cluster-scoped kind.
    pub namespace: Option<String>,
    /// Name.
    pub name: String,
    /// Version.
    pub resource_version: String,
    /// Where it gets values from.
    pub sources: Vec<AuthSource>,
}

/// Parses a `TriggerAuthentication` or `ClusterTriggerAuthentication`.
///
/// # Errors
///
/// A reason when the name or version is missing.
pub fn parse_trigger_auth(kind: AuthKind, v: &Value) -> Result<TriggerAuth, String> {
    let meta = Meta::of(v, kind.wire())?;
    let spec = v.get("spec").unwrap_or(&Value::Null);
    let mut sources = Vec::new();
    let list = |key: &str| {
        spec.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let s = |item: &Value, k: &str| text(item, k).unwrap_or("").to_owned();
    for i in list("secretTargetRef") {
        sources.push(AuthSource::Secret {
            parameter: s(&i, "parameter"),
            secret: s(&i, "name"),
            key: s(&i, "key"),
        });
    }
    for i in list("configMapTargetRef") {
        sources.push(AuthSource::ConfigMap {
            parameter: s(&i, "parameter"),
            name: s(&i, "name"),
            key: s(&i, "key"),
        });
    }
    for i in list("env") {
        sources.push(AuthSource::Env {
            parameter: s(&i, "parameter"),
            env_name: s(&i, "name"),
        });
    }
    if let Some(p) = path(spec, &["podIdentity", "provider"]).and_then(Value::as_str) {
        sources.push(AuthSource::PodIdentity {
            provider: p.to_owned(),
        });
    }
    let handled = [
        "secretTargetRef",
        "configMapTargetRef",
        "env",
        "podIdentity",
    ];
    if let Some(map) = spec.as_object() {
        for field in map.keys().filter(|k| !handled.contains(&k.as_str())) {
            sources.push(AuthSource::Other {
                field: field.clone(),
            });
        }
    }
    Ok(TriggerAuth {
        kind,
        namespace: meta.namespace,
        name: meta.name,
        resource_version: meta.resource_version,
        sources,
    })
}
