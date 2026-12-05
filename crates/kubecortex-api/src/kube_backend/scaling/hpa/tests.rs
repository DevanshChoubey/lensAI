//! HPA conversion. Expected values are `derived` from the Kubernetes API reference for
//! `autoscaling/v2` (`HorizontalPodAutoscaler`: metric types Resource, `ContainerResource`, Pods,
//! Object, External; target types Utilization, `AverageValue`, Value; `behavior`, `conditions`) and
//! from the "Horizontal Pod Autoscaling" task page's `kubectl describe` conditions
//! (`ScalingActive`, `FailedGetResourceMetric`). Object names are fictional (rule E7).

use super::*;
use kubecortex_kube::k8s_openapi::serde_json::{Value, from_value, json};

#[expect(
    clippy::needless_pass_by_value,
    reason = "test helper fed JSON literals"
)]
fn hpa(spec_metrics: Value, current: Value, conditions: Value) -> HorizontalPodAutoscaler {
    from_value(json!({
        "apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
        "metadata": {"name": "orders-worker", "namespace": "checkout", "resourceVersion": "812",
            "ownerReferences": [{"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject",
                "name": "orders-worker", "uid": "u", "controller": true}]},
        "spec": {"scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "orders-worker"},
            "minReplicas": 2, "maxReplicas": 20, "metrics": spec_metrics,
            "behavior": {"scaleDown": {"stabilizationWindowSeconds": 300, "selectPolicy": "Min",
                "policies": [{"type": "Percent", "value": 10, "periodSeconds": 60}]},
                "scaleUp": {"selectPolicy": "Sideways"}}},
        "status": {"currentReplicas": 3, "desiredReplicas": 5, "currentMetrics": current,
            "conditions": conditions}
    }))
    .unwrap()
}

fn all_five() -> Value {
    json!([
        {"type": "Resource", "resource": {"name": "cpu", "target": {"type": "Utilization", "averageUtilization": 70}}},
        {"type": "ContainerResource", "containerResource": {"name": "memory", "container": "app",
            "target": {"type": "AverageValue", "averageValue": "512Mi"}}},
        {"type": "Pods", "pods": {"metric": {"name": "queue_depth"}, "target": {"type": "AverageValue", "averageValue": "500m"}}},
        {"type": "Object", "object": {"metric": {"name": "requests-per-second"},
            "describedObject": {"apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "name": "checkout"},
            "target": {"type": "Value", "value": "2k"}}},
        {"type": "External", "external": {"metric": {"name": "orders_lag", "selector": {"matchLabels": {"queue": "orders"}}},
            "target": {"type": "AverageValue", "averageValue": "30"}}}
    ])
}

#[test]
fn all_five_metric_types_keep_their_identity_and_target() {
    let d = convert(&hpa(all_five(), json!([]), json!([]))).unwrap();
    assert_eq!(d.metrics.len(), 5);
    let kinds: Vec<_> = d.metrics.iter().map(|m| m.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            HpaMetricKind::Resource,
            HpaMetricKind::ContainerResource,
            HpaMetricKind::Pods,
            HpaMetricKind::Object,
            HpaMetricKind::External
        ]
        .map(Known::Value)
    );
    assert_eq!(
        d.metrics[0].target,
        Known::Value(HpaTarget::Utilization { percent: 70 })
    );
    assert_eq!(d.metrics[1].identity.container.as_deref(), Some("app"));
    assert_eq!(
        d.metrics[1].target,
        Known::Value(HpaTarget::AverageValue {
            milli: Milli(512 * 1024 * 1024 * 1000)
        })
    );
    // 500m is half a unit; 2k is 2000 units = 2_000_000 milli; 30 is 30_000 milli
    assert_eq!(
        d.metrics[2].target,
        Known::Value(HpaTarget::AverageValue { milli: Milli(500) })
    );
    assert_eq!(
        d.metrics[3].target,
        Known::Value(HpaTarget::Value {
            milli: Milli(2_000_000)
        })
    );
    assert_eq!(
        d.metrics[3].identity.described.as_deref(),
        Some("networking.k8s.io/v1 Ingress/checkout")
    );
    assert_eq!(
        d.metrics[4].target,
        Known::Value(HpaTarget::AverageValue {
            milli: Milli(30_000)
        })
    );
    assert_eq!(
        d.metrics[4].identity.selector.as_deref(),
        Some("queue=orders")
    );
}

#[test]
fn a_current_value_is_matched_by_type_and_identity_not_position() {
    // derived: status.currentMetrics is a list of its own; the API reference does not promise it
    // is in spec order. The second status entry belongs to the first spec metric.
    let current = json!([
        {"type": "Pods", "pods": {"metric": {"name": "queue_depth"}, "current": {"averageValue": "1200m"}}},
        {"type": "Resource", "resource": {"name": "cpu", "current": {"averageUtilization": 91, "averageValue": "455m"}}}
    ]);
    let d = convert(&hpa(all_five(), current, json!([]))).unwrap();
    assert_eq!(
        d.metrics[0].current,
        HpaCurrent::Measured {
            utilization_percent: Some(91),
            average: Some(Milli(455)),
            value: None
        }
    );
    assert_eq!(
        d.metrics[2].current,
        HpaCurrent::Measured {
            utilization_percent: None,
            average: Some(Milli(1200)),
            value: None
        }
    );
    // a metric the status does not mention is not reported, never zero
    assert!(matches!(
        d.metrics[1].current,
        HpaCurrent::NotReported { .. }
    ));
}

#[test]
fn no_metrics_server_leaves_every_current_value_not_reported() {
    // derived: Kubernetes HPA task page: without a metrics source the HPA shows `<unknown>` and
    // the condition ScalingActive False with reason FailedGetResourceMetric.
    let conditions = json!([
        {"type": "AbleToScale", "status": "True", "reason": "SucceededGetScale", "message": "ok"},
        {"type": "ScalingActive", "status": "False", "reason": "FailedGetResourceMetric",
         "message": "the HPA was unable to compute the replica count: failed to get cpu utilization"}
    ]);
    let d = convert(&hpa(all_five(), json!(null), conditions)).unwrap();
    assert!(
        d.metrics
            .iter()
            .all(|m| matches!(m.current, HpaCurrent::NotReported { .. }))
    );
    assert!(
        d.inactive_reason()
            .unwrap()
            .starts_with("FailedGetResourceMetric: ")
    );
}

#[test]
fn behaviour_conditions_owner_and_target_are_read_verbatim() {
    let d = convert(&hpa(json!([]), json!([]), json!([
        {"type": "ScalingLimited", "status": "True", "reason": "TooManyReplicas", "message": "capped"},
        {"type": "Mystery", "status": "Maybe", "reason": "R", "message": "M"}
    ])))
    .unwrap();
    assert_eq!(
        (
            d.min_replicas,
            d.max_replicas,
            d.current_replicas,
            d.desired_replicas
        ),
        (Some(2), 20, Some(3), Some(5))
    );
    assert_eq!(d.resource_version, "812");
    assert_eq!(
        d.scaled_object_owner().map(|o| o.name.as_str()),
        Some("orders-worker")
    );
    let down = d.behavior.as_ref().unwrap().scale_down.as_ref().unwrap();
    assert_eq!(down.stabilization_window_seconds, Some(300));
    assert_eq!(down.select_policy, Some(Known::Value(SelectPolicy::Min)));
    assert_eq!(
        down.policies,
        vec![HpaPolicy {
            kind: Known::Value(PolicyType::Percent),
            value: 10,
            period_seconds: 60
        }]
    );
    // a selectPolicy the app does not know is unsupported, not the nearest value (rule A3)
    let up = d.behavior.as_ref().unwrap().scale_up.as_ref().unwrap();
    assert!(matches!(up.select_policy, Some(Known::Unsupported { .. })));
    assert!(d.held_at_maximum() && !d.held_at_minimum());
    assert!(matches!(d.conditions[1].kind, Known::Unsupported { .. }));
    assert!(matches!(d.conditions[1].status, Known::Unsupported { .. }));
}

#[test]
fn an_unknown_metric_type_and_a_bad_quantity_are_not_guessed() {
    let d = convert(&hpa(json!([{"type": "Weather"}]), json!([]), json!([]))).unwrap();
    assert!(matches!(d.metrics[0].kind, Known::Unsupported { .. }));
    assert!(matches!(d.metrics[0].target, Known::Unsupported { .. }));
    let bad = json!([{"type": "Pods", "pods": {"metric": {"name": "q"}, "target": {"type": "AverageValue", "averageValue": "lots"}}}]);
    let d = convert(&hpa(bad, json!([]), json!([]))).unwrap();
    assert!(matches!(d.metrics[0].target, Known::Unsupported { .. }));
    // a current value that cannot be read makes the object unreadable rather than zero
    let cur = json!([{"type": "Pods", "pods": {"metric": {"name": "q"}, "current": {"averageValue": "lots"}}}]);
    let pods = json!([{"type": "Pods", "pods": {"metric": {"name": "q"}, "target": {"type": "AverageValue", "averageValue": "1"}}}]);
    assert!(convert(&hpa(pods, cur, json!([]))).is_err());
}

#[test]
fn an_hpa_without_a_resource_version_is_refused() {
    let mut h = hpa(json!([]), json!([]), json!([]));
    h.metadata.resource_version = None;
    assert!(convert(&h).unwrap_err().contains("no resource version"));
}
