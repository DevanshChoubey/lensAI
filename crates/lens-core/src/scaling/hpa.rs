//! `autoscaling/v2` `HorizontalPodAutoscaler` view types: all five metric types with current
//! against target, behaviour and conditions (Wave 11, 11a). Built in `lens-api` from the typed
//! object; the UI only draws them (rule C5). Quantities are exact milli-units (rule A8).

use super::common::{Milli, OwnerLink, TargetRef};
use crate::known::{Known, closed_enum};
use crate::CondState;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

closed_enum! {
    /// `spec.metrics[].type`.
    HpaMetricKind {
        /// `Resource`: cpu or memory of the pods.
        Resource = "Resource",
        /// `ContainerResource`: cpu or memory of one container.
        ContainerResource = "ContainerResource",
        /// `Pods`: a custom metric averaged over the pods.
        Pods = "Pods",
        /// `Object`: a metric of another object.
        Object = "Object",
        /// `External`: a metric from outside the cluster.
        External = "External",
    }
}

/// What a metric is, enough to tell two metrics apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MetricIdentity {
    /// The resource name (`cpu`) or the metric name.
    pub name: String,
    /// The container, for `ContainerResource`.
    pub container: Option<String>,
    /// The metric's label selector, `k=v,k=v` sorted; `None` when there is none.
    pub selector: Option<String>,
    /// The described object `apiVersion kind/name`, for `Object`.
    pub described: Option<String>,
}

/// A target (`spec.metrics[].*.target`): the type is closed, a value is exact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HpaTarget {
    /// `Utilization`: percent of the pods' requests.
    Utilization {
        /// `averageUtilization`.
        percent: u32,
    },
    /// `AverageValue`: per pod.
    AverageValue {
        /// `averageValue` in milli-units.
        milli: Milli,
    },
    /// `Value`: the metric itself.
    Value {
        /// `value` in milli-units.
        milli: Milli,
    },
}

/// What `status.currentMetrics` says for one metric.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HpaCurrent {
    /// The status has an entry for this metric.
    Measured {
        /// `current.averageUtilization`.
        utilization_percent: Option<u32>,
        /// `current.averageValue` in milli-units.
        average: Option<Milli>,
        /// `current.value` in milli-units.
        value: Option<Milli>,
    },
    /// The status has no entry for this metric (for example no metrics server). Not zero.
    NotReported {
        /// Why this is unknown, naming the field.
        reason: String,
    },
}

/// One metric of the HPA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HpaMetric {
    /// Which of the five types.
    pub kind: Known<HpaMetricKind>,
    /// What is measured.
    pub identity: MetricIdentity,
    /// The target.
    pub target: Known<HpaTarget>,
    /// The current value as the status reports it.
    pub current: HpaCurrent,
}

closed_enum! {
    /// `behavior.*.selectPolicy`.
    SelectPolicy {
        /// `Max`.
        Max = "Max",
        /// `Min`.
        Min = "Min",
        /// `Disabled`.
        Disabled = "Disabled",
    }
}

closed_enum! {
    /// `behavior.*.policies[].type`.
    PolicyType {
        /// `Pods`.
        Pods = "Pods",
        /// `Percent`.
        Percent = "Percent",
    }
}

/// One scaling policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HpaPolicy {
    /// `Pods` or `Percent`.
    pub kind: Known<PolicyType>,
    /// `value`.
    pub value: i64,
    /// `periodSeconds`.
    pub period_seconds: i64,
}

/// `behavior.scaleUp` or `behavior.scaleDown`. Unset fields stay `None` (the API server's
/// defaults are documented, not applied here, rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HpaRules {
    /// `stabilizationWindowSeconds`.
    pub stabilization_window_seconds: Option<i64>,
    /// `selectPolicy`.
    pub select_policy: Option<Known<SelectPolicy>>,
    /// `policies`.
    pub policies: Vec<HpaPolicy>,
}

/// `spec.behavior`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HpaBehavior {
    /// `scaleUp`.
    pub scale_up: Option<HpaRules>,
    /// `scaleDown`.
    pub scale_down: Option<HpaRules>,
}

closed_enum! {
    /// `status.conditions[].type` of an HPA.
    HpaConditionType {
        /// `AbleToScale`.
        AbleToScale = "AbleToScale",
        /// `ScalingActive`.
        ScalingActive = "ScalingActive",
        /// `ScalingLimited`.
        ScalingLimited = "ScalingLimited",
    }
}

/// One HPA condition: type and status closed, reason and message verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HpaCondition {
    /// The type.
    pub kind: Known<HpaConditionType>,
    /// The status.
    pub status: Known<CondState>,
    /// The reason, verbatim.
    pub reason: String,
    /// The message, verbatim.
    pub message: String,
}

/// One HPA in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HpaDetail {
    /// Namespace.
    pub namespace: String,
    /// Name.
    pub name: String,
    /// The version a gated action binds to.
    pub resource_version: String,
    /// `spec.scaleTargetRef`.
    pub target: TargetRef,
    /// `metadata.ownerReferences`.
    pub owners: Vec<OwnerLink>,
    /// `spec.minReplicas`.
    pub min_replicas: Option<u32>,
    /// `spec.maxReplicas`.
    pub max_replicas: u32,
    /// `status.currentReplicas`.
    pub current_replicas: Option<u32>,
    /// `status.desiredReplicas`.
    pub desired_replicas: Option<u32>,
    /// `status.lastScaleTime`.
    pub last_scale_time: Option<SystemTime>,
    /// The metrics, in spec order.
    pub metrics: Vec<HpaMetric>,
    /// `spec.behavior`.
    pub behavior: Option<HpaBehavior>,
    /// `status.conditions`.
    pub conditions: Vec<HpaCondition>,
}

impl HpaDetail {
    /// The condition of type `kind`.
    pub fn condition(&self, kind: HpaConditionType) -> Option<&HpaCondition> {
        self.conditions
            .iter()
            .find(|c| c.kind == Known::Value(kind))
    }

    /// The `ScaledObject` that owns this HPA, from `ownerReferences` (apiVersion group `keda.sh`).
    pub fn scaled_object_owner(&self) -> Option<&OwnerLink> {
        self.owners
            .iter()
            .find(|o| o.kind == "ScaledObject" && o.api_version.starts_with("keda.sh/"))
    }

    /// `ScalingLimited` is `True` with reason `TooFewReplicas` (held at the minimum).
    pub fn held_at_minimum(&self) -> bool {
        self.limited_with("TooFewReplicas")
    }

    /// `ScalingLimited` is `True` with reason `TooManyReplicas` (held at the maximum).
    pub fn held_at_maximum(&self) -> bool {
        self.limited_with("TooManyReplicas")
    }

    fn limited_with(&self, reason: &str) -> bool {
        self.condition(HpaConditionType::ScalingLimited).is_some_and(|c| {
            c.status == Known::Value(CondState::True) && c.reason == reason
        })
    }

    /// Why the HPA is not computing a count: `ScalingActive` is `False`, with its reason and
    /// message as reported. `None` when it is active, unknown or not reported.
    pub fn inactive_reason(&self) -> Option<String> {
        let c = self.condition(HpaConditionType::ScalingActive)?;
        (c.status == Known::Value(CondState::False))
            .then(|| format!("{}: {}", c.reason, c.message))
    }
}
