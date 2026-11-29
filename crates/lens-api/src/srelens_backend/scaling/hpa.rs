//! `autoscaling/v2` HorizontalPodAutoscaler to [`HpaDetail`], from the typed object (Wave 11,
//! 11a). All five metric types, current values matched to their metric by type and identity
//! (never by position), behaviour and conditions. A value the app does not understand is
//! `Unsupported`; a missing current value is `NotReported`, never zero (rule A1).

use super::super::convert::system_time;
use lens_core::{
    CondState, HpaBehavior, HpaCondition, HpaConditionType, HpaCurrent, HpaDetail, HpaMetric,
    HpaMetricKind, HpaPolicy, HpaRules, HpaTarget, Known, MetricIdentity, Milli, OwnerLink,
    PolicyType, SelectPolicy, TargetRef,
};
use srelens_kube::k8s_openapi::api::autoscaling::v2::{
    HPAScalingPolicy, HPAScalingRules, HorizontalPodAutoscaler, MetricIdentifier, MetricSpec,
    MetricStatus, MetricTarget, MetricValueStatus,
};
use srelens_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, Time};
use std::time::SystemTime;

fn whole(n: i32, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} {n} is not a whole replica count"))
}

fn selector(s: Option<&LabelSelector>) -> Option<String> {
    let s = s?;
    let mut parts: Vec<String> = s
        .match_labels
        .iter()
        .flatten()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    for e in s.match_expressions.iter().flatten() {
        parts.push(format!(
            "{} {} ({})",
            e.key,
            e.operator,
            e.values
                .iter()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    parts.sort();
    (!parts.is_empty()).then(|| parts.join(","))
}

fn identity_of(m: &MetricIdentifier) -> MetricIdentity {
    MetricIdentity {
        name: m.name.clone(),
        container: None,
        selector: selector(m.selector.as_ref()),
        described: None,
    }
}

fn target(t: &MetricTarget) -> Known<HpaTarget> {
    let milli = |q: &Option<_>, field: &str| -> Result<Milli, String> {
        let q: &srelens_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity = q
            .as_ref()
            .ok_or_else(|| format!("target type {} has no {field}", t.type_))?;
        Milli::parse(&q.0).map_err(|e| format!("{field} {:?}: {e}", q.0))
    };
    let built = match t.type_.as_str() {
        "Utilization" => t
            .average_utilization
            .ok_or_else(|| "target type Utilization has no averageUtilization".to_owned())
            .and_then(|p| whole(p, "averageUtilization"))
            .map(|percent| HpaTarget::Utilization { percent }),
        "AverageValue" => {
            milli(&t.average_value, "averageValue").map(|milli| HpaTarget::AverageValue { milli })
        }
        "Value" => milli(&t.value, "value").map(|milli| HpaTarget::Value { milli }),
        other => Err(format!("unknown metric target type '{other}'")),
    };
    match built {
        Ok(v) => Known::Value(v),
        Err(reason) => Known::Unsupported { reason },
    }
}

fn measured(c: &MetricValueStatus) -> Result<HpaCurrent, String> {
    let q = |v: &Option<srelens_kube::k8s_openapi::apimachinery::pkg::api::resource::Quantity>| {
        v.as_ref()
            .map(|q| Milli::parse(&q.0).map_err(|e| format!("current {:?}: {e}", q.0)))
            .transpose()
    };
    Ok(HpaCurrent::Measured {
        utilization_percent: c
            .average_utilization
            .map(|p| whole(p, "current averageUtilization"))
            .transpose()?,
        average: q(&c.average_value)?,
        value: q(&c.value)?,
    })
}

/// The identity and the status entry of a spec, by type and identity (never by position).
fn spec_identity(m: &MetricSpec) -> (Known<HpaMetricKind>, MetricIdentity, Option<&MetricTarget>) {
    let kind = HpaMetricKind::parse("metric type", &m.type_);
    match (
        &kind,
        &m.resource,
        &m.container_resource,
        &m.pods,
        &m.object,
        &m.external,
    ) {
        (Known::Value(HpaMetricKind::Resource), Some(r), ..) => (
            kind.clone(),
            MetricIdentity {
                name: r.name.clone(),
                ..Default::default()
            },
            Some(&r.target),
        ),
        (Known::Value(HpaMetricKind::ContainerResource), _, Some(r), ..) => (
            kind.clone(),
            MetricIdentity {
                name: r.name.clone(),
                container: Some(r.container.clone()),
                ..Default::default()
            },
            Some(&r.target),
        ),
        (Known::Value(HpaMetricKind::Pods), _, _, Some(p), ..) => {
            (kind.clone(), identity_of(&p.metric), Some(&p.target))
        }
        (Known::Value(HpaMetricKind::Object), _, _, _, Some(o), _) => {
            let mut id = identity_of(&o.metric);
            let d = &o.described_object;
            id.described = Some(format!(
                "{} {}/{}",
                d.api_version.as_deref().unwrap_or(""),
                d.kind,
                d.name
            ));
            (kind.clone(), id, Some(&o.target))
        }
        (Known::Value(HpaMetricKind::External), _, _, _, _, Some(e)) => {
            (kind.clone(), identity_of(&e.metric), Some(&e.target))
        }
        _ => (kind, MetricIdentity::default(), None),
    }
}

fn status_identity(
    s: &MetricStatus,
) -> Option<(Known<HpaMetricKind>, MetricIdentity, &MetricValueStatus)> {
    let kind = HpaMetricKind::parse("metric type", &s.type_);
    let found = match (
        &kind,
        &s.resource,
        &s.container_resource,
        &s.pods,
        &s.object,
        &s.external,
    ) {
        (Known::Value(HpaMetricKind::Resource), Some(r), ..) => (
            MetricIdentity {
                name: r.name.clone(),
                ..Default::default()
            },
            &r.current,
        ),
        (Known::Value(HpaMetricKind::ContainerResource), _, Some(r), ..) => (
            MetricIdentity {
                name: r.name.clone(),
                container: Some(r.container.clone()),
                ..Default::default()
            },
            &r.current,
        ),
        (Known::Value(HpaMetricKind::Pods), _, _, Some(p), ..) => {
            (identity_of(&p.metric), &p.current)
        }
        (Known::Value(HpaMetricKind::Object), _, _, _, Some(o), _) => {
            let mut id = identity_of(&o.metric);
            let d = &o.described_object;
            id.described = Some(format!(
                "{} {}/{}",
                d.api_version.as_deref().unwrap_or(""),
                d.kind,
                d.name
            ));
            (id, &o.current)
        }
        (Known::Value(HpaMetricKind::External), _, _, _, _, Some(e)) => {
            (identity_of(&e.metric), &e.current)
        }
        _ => return None,
    };
    Some((kind, found.0, found.1))
}

fn metrics(h: &HorizontalPodAutoscaler) -> Result<Vec<HpaMetric>, String> {
    let status: Vec<_> = h
        .status
        .as_ref()
        .and_then(|s| s.current_metrics.as_ref())
        .into_iter()
        .flatten()
        .filter_map(status_identity)
        .collect();
    let mut out = Vec::new();
    for m in h
        .spec
        .as_ref()
        .and_then(|s| s.metrics.as_ref())
        .into_iter()
        .flatten()
    {
        let (kind, identity, tgt) = spec_identity(m);
        let target = tgt.map_or_else(
            || Known::Unsupported {
                reason: format!("metric type '{}' has no usable source", m.type_),
            },
            target,
        );
        let current = match status
            .iter()
            .find(|(k, id, _)| *k == kind && *id == identity)
        {
            Some((_, _, c)) => measured(c)?,
            None => HpaCurrent::NotReported {
                reason: "status.currentMetrics has no entry for this metric".to_owned(),
            },
        };
        out.push(HpaMetric {
            kind,
            identity,
            target,
            current,
        });
    }
    Ok(out)
}

fn policy(p: &HPAScalingPolicy) -> Result<HpaPolicy, String> {
    Ok(HpaPolicy {
        kind: PolicyType::parse("policy type", &p.type_),
        value: i64::from(p.value),
        period_seconds: i64::from(p.period_seconds),
    })
}

fn rules(r: &HPAScalingRules) -> Result<HpaRules, String> {
    Ok(HpaRules {
        stabilization_window_seconds: r.stabilization_window_seconds.map(i64::from),
        select_policy: r
            .select_policy
            .as_deref()
            .map(|s| SelectPolicy::parse("selectPolicy", s)),
        policies: r
            .policies
            .iter()
            .flatten()
            .map(policy)
            .collect::<Result<_, _>>()?,
    })
}

fn time(t: Option<&Time>) -> Option<SystemTime> {
    t.and_then(|Time(ts)| system_time(*ts))
}

/// Converts one HPA.
///
/// # Errors
///
/// Why the object cannot be shown without a wrong number: no name, no resource version, a
/// negative replica count or an unreadable quantity.
pub(super) fn convert(h: &HorizontalPodAutoscaler) -> Result<HpaDetail, String> {
    let name = h.metadata.name.clone().ok_or("an HPA has no name")?;
    let namespace = h
        .metadata
        .namespace
        .clone()
        .ok_or_else(|| format!("HPA {name} has no namespace"))?;
    let resource_version = h
        .metadata
        .resource_version
        .clone()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("HPA {name} has no resource version"))?;
    let spec = h
        .spec
        .as_ref()
        .ok_or_else(|| format!("HPA {namespace}/{name} has no spec"))?;
    let status = h.status.as_ref();
    let fail = |e: String| format!("HPA {namespace}/{name}: {e}");
    Ok(HpaDetail {
        resource_version,
        target: TargetRef {
            api_version: spec
                .scale_target_ref
                .api_version
                .clone()
                .unwrap_or_default(),
            kind: spec.scale_target_ref.kind.clone(),
            name: spec.scale_target_ref.name.clone(),
        },
        owners: h
            .metadata
            .owner_references
            .iter()
            .flatten()
            .map(|o| OwnerLink {
                api_version: o.api_version.clone(),
                kind: o.kind.clone(),
                name: o.name.clone(),
                controller: o.controller.unwrap_or(false),
            })
            .collect(),
        min_replicas: spec
            .min_replicas
            .map(|n| whole(n, "minReplicas"))
            .transpose()
            .map_err(fail)?,
        max_replicas: whole(spec.max_replicas, "maxReplicas").map_err(fail)?,
        current_replicas: status
            .and_then(|s| s.current_replicas)
            .map(|n| whole(n, "currentReplicas"))
            .transpose()
            .map_err(fail)?,
        desired_replicas: status
            .map(|s| whole(s.desired_replicas, "desiredReplicas"))
            .transpose()
            .map_err(fail)?,
        last_scale_time: time(status.and_then(|s| s.last_scale_time.as_ref())),
        metrics: metrics(h).map_err(fail)?,
        behavior: spec
            .behavior
            .as_ref()
            .map(|b| -> Result<HpaBehavior, String> {
                Ok(HpaBehavior {
                    scale_up: b.scale_up.as_ref().map(rules).transpose()?,
                    scale_down: b.scale_down.as_ref().map(rules).transpose()?,
                })
            })
            .transpose()
            .map_err(fail)?,
        conditions: status
            .and_then(|s| s.conditions.as_ref())
            .into_iter()
            .flatten()
            .map(|c| HpaCondition {
                kind: HpaConditionType::parse("condition type", &c.type_),
                status: CondState::parse("condition status", &c.status),
                reason: c.reason.clone().unwrap_or_default(),
                message: c.message.clone().unwrap_or_default(),
            })
            .collect(),
        namespace,
        name,
    })
}

#[cfg(test)]
mod tests;
