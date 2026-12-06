//! The mock's scaling states as data (Wave 11; `design/mock/NOTES.md` "Scaling and Secret sync").
//! All names are fictional (rule E7). The objects are written as the API would return them and
//! parsed by the same `kubecortex-core` parsers the real backend uses, so a fixture cannot show a
//! shape the parsers do not read.

use kubecortex_core::{
    AuthKind, CondState, HpaCondition, HpaConditionType, HpaCurrent, HpaDetail, HpaMetric,
    HpaMetricKind, HpaTarget, KarpenterInputs, KedaInputs, Known, ManagedBy, MetricIdentity,
    NodeMark, OwnerLink, PendingPod, PodEvent, Protection, ScalableKind, ScalingInputs, TargetRef,
    ToolRead, WorkloadInfo, WorkloadRef, parse_node_claim, parse_node_pool, parse_scaled_object,
    parse_trigger_auth, parse_vpa,
};
use serde_json::{Value, json};
use std::time::{Duration, UNIX_EPOCH};

fn ok<T>(r: Result<T, String>) -> Vec<T> {
    // Fixture JSON is written here; a mistake would make the fixture's own tests fail loudly
    // (the parsers' errors are asserted empty by `mock_inputs_parse_completely`).
    r.into_iter().collect()
}

fn workload(kind: ScalableKind, ns: &str, name: &str) -> WorkloadRef {
    WorkloadRef {
        kind,
        namespace: ns.to_owned(),
        name: name.to_owned(),
    }
}

fn info(w: WorkloadRef, rv: &str, spec: u32, ready: u32, managed: ManagedBy) -> WorkloadInfo {
    WorkloadInfo {
        workload: w,
        resource_version: rv.to_owned(),
        spec_replicas: Some(spec),
        status_replicas: spec,
        ready_replicas: ready,
        managed_by: managed,
    }
}

fn cpu_metric(target: u32, current: Option<u32>) -> HpaMetric {
    HpaMetric {
        kind: Known::Value(HpaMetricKind::Resource),
        identity: MetricIdentity {
            name: "cpu".into(),
            ..Default::default()
        },
        target: Known::Value(HpaTarget::Utilization { percent: target }),
        current: current.map_or_else(
            || HpaCurrent::NotReported {
                reason: "status.currentMetrics has no entry for this metric".into(),
            },
            |c| HpaCurrent::Measured {
                utilization_percent: Some(c),
                average: None,
                value: None,
            },
        ),
    }
}

fn condition(
    kind: HpaConditionType,
    status: CondState,
    reason: &str,
    message: &str,
) -> HpaCondition {
    HpaCondition {
        kind: Known::Value(kind),
        status: Known::Value(status),
        reason: reason.to_owned(),
        message: message.to_owned(),
    }
}

fn hpa(
    name: &str,
    target: &str,
    range: (u32, u32),
    now: (u32, u32),
    metrics: Vec<HpaMetric>,
    conditions: Vec<HpaCondition>,
    owners: Vec<OwnerLink>,
) -> HpaDetail {
    HpaDetail {
        namespace: "checkout".to_owned(),
        name: name.to_owned(),
        resource_version: "5102".to_owned(),
        target: TargetRef {
            api_version: "apps/v1".into(),
            kind: "Deployment".into(),
            name: target.into(),
        },
        owners,
        min_replicas: Some(range.0),
        max_replicas: range.1,
        current_replicas: Some(now.0),
        desired_replicas: Some(now.1),
        last_scale_time: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        metrics,
        behavior: None,
        conditions,
    }
}

fn scaled_object() -> Value {
    json!({
        "metadata": {"name": "orders-worker", "namespace": "checkout", "resourceVersion": "7301",
            "annotations": {"autoscaling.keda.sh/paused": "true"}},
        "spec": {"scaleTargetRef": {"name": "orders-worker"}, "minReplicaCount": 2, "maxReplicaCount": 20,
            "triggers": [{"type": "rabbitmq", "metadata": {"queueName": "orders", "mode": "QueueLength", "value": "50"},
                "authenticationRef": {"name": "rabbitmq-credentials"}},
                {"type": "cron", "metadata": {"timezone": "Asia/Kolkata", "start": "0 8 * * *", "end": "0 20 * * *", "desiredReplicas": "6"}}]},
        "status": {"hpaName": "keda-hpa-orders-worker", "externalMetricNames": ["s0-rabbitmq-orders"],
            "conditions": [{"type": "Ready", "status": "True", "reason": "ScaledObjectReady", "message": "ScaledObject is defined correctly and is ready for scaling"},
                {"type": "Paused", "status": "True", "reason": "ScaledObjectPaused", "message": "ScaledObject is paused"}]}
    })
}

fn trigger_auth() -> Value {
    json!({
        "metadata": {"name": "rabbitmq-credentials", "namespace": "checkout", "resourceVersion": "7302"},
        "spec": {"secretTargetRef": [{"parameter": "host", "name": "orders-rabbitmq", "key": "connection-string"}]}
    })
}

fn vpa() -> Value {
    json!({
        "metadata": {"name": "fraud-score", "namespace": "payments", "resourceVersion": "9120"},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "StatefulSet", "name": "fraud-score"},
            "updatePolicy": {"updateMode": "Off"}},
        "status": {"recommendation": {"containerRecommendations": [{"containerName": "scorer",
            "lowerBound": {"cpu": "250m", "memory": "512Mi"}, "target": {"cpu": "500m", "memory": "1Gi"},
            "upperBound": {"cpu": "1", "memory": "2Gi"}}]}}
    })
}

fn pool(name: &str, rv: &str, limit_mem: &str, used_mem: &str) -> Value {
    json!({
        "metadata": {"name": name, "resourceVersion": rv},
        "spec": {"limits": {"memory": limit_mem}, "disruption": {"consolidationPolicy": "WhenEmpty", "consolidateAfter": "30s"}},
        "status": {"resources": {"memory": used_mem}}
    })
}

fn claim() -> Value {
    json!({
        "metadata": {"name": "burst-q9w4z", "resourceVersion": "9900", "labels": {"karpenter.sh/nodepool": "burst",
            "node.kubernetes.io/instance-type": "m6i.xlarge"}},
        "status": {"conditions": [{"type": "Launched", "status": "True"}, {"type": "Registered", "status": "False"}]}
    })
}

fn pending(ns: &str, name: &str, w: &WorkloadRef, path: &str, why: &str) -> PendingPod {
    PendingPod {
        namespace: ns.to_owned(),
        name: name.to_owned(),
        controller: Some(w.clone()),
        controller_path: path.to_owned(),
        scheduled_reason: "Unschedulable".to_owned(),
        scheduled_message: why.to_owned(),
    }
}

fn event(ns: &str, pod: &str, reason: &str, message: &str) -> PodEvent {
    PodEvent {
        namespace: ns.to_owned(),
        pod: pod.to_owned(),
        reason: reason.to_owned(),
        message: message.to_owned(),
        reporting: "karpenter".to_owned(),
        at: Some(UNIX_EPOCH + Duration::from_mins(28_333_335)),
    }
}

fn mock_workloads() -> Vec<WorkloadInfo> {
    vec![
        info(
            workload(ScalableKind::Deployment, "checkout", "orders-worker"),
            "6100",
            5,
            2,
            ManagedBy::None,
        ),
        info(
            workload(ScalableKind::Deployment, "checkout", "search-indexer"),
            "6101",
            2,
            2,
            ManagedBy::None,
        ),
        info(
            workload(ScalableKind::StatefulSet, "payments", "fraud-score"),
            "6102",
            2,
            1,
            ManagedBy::None,
        ),
        info(
            workload(ScalableKind::Deployment, "payments", "payments-gateway"),
            "6103",
            3,
            1,
            ManagedBy::ArgoCd {
                app: "payments-gateway".into(),
            },
        ),
    ]
}

fn mock_hpas() -> Vec<HpaDetail> {
    let owner = OwnerLink {
        api_version: "keda.sh/v1alpha1".into(),
        kind: "ScaledObject".into(),
        name: "orders-worker".into(),
        controller: true,
    };
    let mut indexer = hpa(
        "search-indexer",
        "search-indexer",
        (1, 6),
        (2, 2),
        vec![cpu_metric(75, None)],
        vec![condition(
            HpaConditionType::ScalingActive,
            CondState::False,
            "FailedGetResourceMetric",
            "the HPA was unable to compute the replica count: failed to get cpu utilization: unable to get metrics for resource cpu",
        )],
        vec![],
    );
    indexer.resource_version = "5103".into();
    vec![
        hpa(
            "keda-hpa-orders-worker",
            "orders-worker",
            (2, 20),
            (2, 5),
            vec![cpu_metric(70, Some(91))],
            vec![condition(
                HpaConditionType::AbleToScale,
                CondState::True,
                "SucceededGetScale",
                "the HPA controller was able to get the target's current scale",
            )],
            vec![owner],
        ),
        indexer,
    ]
}

fn mock_pending() -> Vec<PendingPod> {
    let orders = workload(ScalableKind::Deployment, "checkout", "orders-worker");
    let fraud = workload(ScalableKind::StatefulSet, "payments", "fraud-score");
    let path = "Pod to ReplicaSet orders-worker-6d5 to Deployment orders-worker";
    let why = "0/4 nodes are available: 4 Insufficient cpu.";
    let mut pods: Vec<PendingPod> = ["a", "b", "c"]
        .iter()
        .map(|n| {
            pending(
                "checkout",
                &format!("orders-worker-6d5-{n}"),
                &orders,
                path,
                why,
            )
        })
        .collect();
    pods.push(pending(
        "payments",
        "fraud-score-1",
        &fraud,
        "Pod to StatefulSet fraud-score",
        "0/4 nodes are available: 4 Insufficient memory.",
    ));
    pods
}

fn mock_events() -> Vec<PodEvent> {
    let nominated = "Pod should schedule on: nodeclaim/burst-q9w4z";
    let mut events: Vec<PodEvent> = ["a", "b", "c"]
        .iter()
        .map(|n| {
            event(
                "checkout",
                &format!("orders-worker-6d5-{n}"),
                "Nominated",
                nominated,
            )
        })
        .collect();
    events.push(event(
        "payments",
        "fraud-score-1",
        "FailedScheduling",
        "all available instance types exceed limits for nodepool: \"general\"",
    ));
    events
}

/// The mock's scaling home: `orders-worker` (a paused `ScaledObject`, its HPA and three pending
/// pods nominated to a `NodeClaim`), `fraud-score` (a VPA, a pending pod and a pool at its
/// limit), `search-indexer` (an HPA with no metrics) and `payments-gateway` (no autoscaler,
/// managed by Argo CD).
pub fn mock_inputs() -> ScalingInputs {
    ScalingInputs {
        workloads: mock_workloads(),
        hpas: ToolRead::Read(mock_hpas()),
        vpas: ToolRead::Read(ok(parse_vpa(&vpa()))),
        keda: ToolRead::Read(KedaInputs {
            scaled_objects: ok(parse_scaled_object(&scaled_object())),
            auths: ok(parse_trigger_auth(
                AuthKind::TriggerAuthentication,
                &trigger_auth(),
            )),
        }),
        karpenter: ToolRead::Read(KarpenterInputs {
            pools: [
                pool("burst", "9800", "128Gi", "96Gi"),
                pool("general", "9801", "64Gi", "64Gi"),
            ]
            .iter()
            .flat_map(|p| ok(parse_node_pool(p)))
            .collect(),
            claims: ok(parse_node_claim(&claim())),
            nodes: vec![NodeMark {
                node: "ip-10-4-1-21.example.internal".into(),
                resource_version: "3300".into(),
                protection: Protection::Protected,
            }],
        }),
        pending: mock_pending(),
        events: ToolRead::Read(mock_events()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_inputs_parse_completely() {
        // Every fixture object must go through its parser; none is silently dropped by `ok`.
        assert!(parse_vpa(&vpa()).is_ok());
        assert!(parse_scaled_object(&scaled_object()).is_ok());
        assert!(parse_trigger_auth(AuthKind::TriggerAuthentication, &trigger_auth()).is_ok());
        assert!(parse_node_pool(&pool("burst", "1", "1Gi", "1Gi")).is_ok());
        assert!(parse_node_claim(&claim()).is_ok());
        let i = mock_inputs();
        assert_eq!(i.vpas.value().map(Vec::len), Some(1));
        assert_eq!(
            i.keda
                .value()
                .map(|k| (k.scaled_objects.len(), k.auths.len())),
            Some((1, 1))
        );
        assert_eq!(
            i.karpenter.value().map(|k| (k.pools.len(), k.claims.len())),
            Some((2, 1))
        );
    }
}
