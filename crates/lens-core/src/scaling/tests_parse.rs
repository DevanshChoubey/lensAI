//! Parsers and small rules. Every expected value is `derived` from the cited reference, with the
//! reasoning in the test; none is copied from the code's output (rule A6).

use super::*;
use crate::CondState;
use crate::Known;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn ann(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn quantities_are_exact_integers() {
    // derived: Kubernetes resource.Quantity: MilliValue() is ceil(q*1000); `250m` is 250, `3` is
    // 3000, `1500m` stays 1500 (k8s.io/apimachinery resource/quantity.go docs, read 2026-11-30).
    assert_eq!(Milli::parse("250m").unwrap(), Milli(250));
    assert_eq!(Milli::parse("3").unwrap(), Milli(3000));
    assert_eq!(Milli(3000).display(), "3");
    assert_eq!(Milli(1500).display(), "1500m");
    // derived: a negative or malformed quantity is never turned into a number.
    assert!(Milli::parse("-1").is_err());
    assert!(Milli::parse("x").is_err());
}

#[test]
fn amounts_use_the_unit_of_their_resource() {
    // derived: Karpenter NodePool `spec.limits` is a ResourceList; cpu in cores/millicores,
    // memory in bytes, `nodes` a plain count (Karpenter NodePool docs, limits, read 2026-11-30).
    assert_eq!(Amount::parse("cpu", "32").unwrap(), Amount::Cpu(32_000));
    assert_eq!(
        Amount::parse("memory", "64Gi").unwrap(),
        Amount::Bytes(64 * 1024 * 1024 * 1024)
    );
    assert_eq!(Amount::parse("nodes", "10").unwrap(), Amount::Count(10));
    assert_eq!(Amount::Bytes(64 * 1024 * 1024 * 1024).display(), "64Gi");
    assert_eq!(Amount::Cpu(32_000).display(), "32");
    assert_eq!(Amount::Cpu(420).display(), "420m");
    // different units are never compared
    assert_eq!(Amount::Cpu(1).reaches(Amount::Bytes(1)), None);
}

#[test]
fn keda_pause_states_follow_the_two_annotations() {
    // derived: KEDA docs "Pausing autoscaling" (keda.sh/docs/2.16/concepts/scaling-deployments,
    // read 2026-11-30): `autoscaling.keda.sh/paused: "true"` pauses, `"false"` unpauses;
    // `paused-replicas: "N"` scales to N and pauses. Anything else is not understood.
    let k = KedaPause::of;
    assert_eq!(k(&ann(&[])), KedaPause::Running);
    assert_eq!(k(&ann(&[(KEDA_PAUSED, "false")])), KedaPause::Running);
    assert_eq!(k(&ann(&[(KEDA_PAUSED, "true")])), KedaPause::Paused);
    assert_eq!(
        k(&ann(&[(KEDA_PAUSED_REPLICAS, "0")])),
        KedaPause::PausedAtReplicas { replicas: 0 }
    );
    assert!(matches!(
        k(&ann(&[(KEDA_PAUSED, "yes")])),
        KedaPause::Unsupported { .. }
    ));
    assert!(matches!(
        k(&ann(&[(KEDA_PAUSED_REPLICAS, "many")])),
        KedaPause::Unsupported { .. }
    ));
    // the docs do not say which wins when both are set: the app says it does not know.
    assert!(matches!(
        k(&ann(&[(KEDA_PAUSED, "true"), (KEDA_PAUSED_REPLICAS, "2")])),
        KedaPause::Unsupported { .. }
    ));
    assert!(KedaPause::Paused.is_paused());
    assert!(!KedaPause::Running.is_paused());
}

#[test]
fn protection_reads_only_the_documented_true() {
    // derived: Karpenter disruption docs (karpenter.sh/docs/concepts/disruption, read
    // 2026-11-30): `karpenter.sh/do-not-disrupt: "true"` on a node or pod blocks voluntary
    // disruption; pods also accept a duration, which this app does not interpret.
    assert_eq!(Protection::of(&ann(&[])), Protection::NotProtected);
    assert_eq!(
        Protection::of(&ann(&[(DO_NOT_DISRUPT, "true")])),
        Protection::Protected
    );
    assert!(matches!(
        Protection::of(&ann(&[(DO_NOT_DISRUPT, "30m")])),
        Protection::Unsupported { .. }
    ));
}

fn claim(conds: &[(&str, &str)]) -> NodeClaim {
    let conditions: Vec<Value> = conds
        .iter()
        .map(|(t, s)| json!({"type": t, "status": s, "reason": "r", "message": "m"}))
        .collect();
    parse_node_claim(&json!({
        "metadata": {"name": "general-v7n3t", "resourceVersion": "9",
            "labels": {"karpenter.sh/nodepool": "general", "node.kubernetes.io/instance-type": "c-4x"}},
        "status": {"nodeName": "node-3", "providerID": "aws:///eu-a/i-0example", "conditions": conditions}
    }))
    .unwrap()
}

#[test]
fn node_claim_stage_follows_the_lifecycle_order() {
    // derived: Karpenter NodeClaim lifecycle (docs "NodeClaims": Launched, then Registered, then
    // Initialized, then Ready, read 2026-11-30): the first of those that is not True is where the
    // claim is; all three True with Ready not True is NotReady.
    let stage = |c: &[(&str, &str)]| claim(c).stage();
    let ready = [
        ("Launched", "True"),
        ("Registered", "True"),
        ("Initialized", "True"),
        ("Ready", "True"),
    ];
    assert_eq!(stage(&ready), Known::Value(NodeClaimStage::Ready));
    assert_eq!(
        stage(&[
            ("Launched", "Unknown"),
            ("Registered", "Unknown"),
            ("Ready", "Unknown")
        ]),
        Known::Value(NodeClaimStage::Launching)
    );
    assert_eq!(
        stage(&[
            ("Launched", "True"),
            ("Registered", "False"),
            ("Ready", "False")
        ]),
        Known::Value(NodeClaimStage::Registering)
    );
    assert_eq!(
        stage(&[
            ("Launched", "True"),
            ("Registered", "True"),
            ("Initialized", "False"),
            ("Ready", "False")
        ]),
        Known::Value(NodeClaimStage::Initializing)
    );
    assert_eq!(
        stage(&[
            ("Launched", "True"),
            ("Registered", "True"),
            ("Initialized", "True"),
            ("Ready", "False")
        ]),
        Known::Value(NodeClaimStage::NotReady)
    );
    // an unknown status string is unsupported, not mapped to the nearest stage (rule A3)
    assert!(matches!(
        stage(&[("Launched", "Maybe")]),
        Known::Unsupported { .. }
    ));
    let c = claim(&ready);
    assert_eq!(c.nodepool_label.as_deref(), Some("general"));
    assert_eq!(c.node_name.as_deref(), Some("node-3"));
    assert_eq!(c.instance_type.as_deref(), Some("c-4x"));
}

#[test]
fn node_pool_limits_are_read_against_usage() {
    // derived: Karpenter NodePool reference: `spec.limits` caps the resources of nodes the pool
    // owns and `status.resources` reports what it holds now (read 2026-11-30). Hand-written
    // object: cpu 16 of 32 is below its limit, memory 64Gi of 64Gi has reached it.
    let pool = parse_node_pool(&json!({
        "metadata": {"name": "general", "resourceVersion": "3"},
        "spec": {"limits": {"cpu": "32", "memory": "64Gi"},
            "disruption": {"consolidationPolicy": "WhenEmptyOrUnderutilized", "consolidateAfter": "5m"},
            "template": {"spec": {"expireAfter": "720h",
                "taints": [{"key": "dedicated", "value": "burst", "effect": "NoSchedule"}],
                "nodeClassRef": {"group": "karpenter.k8s.example.com", "kind": "ExampleNodeClass", "name": "default"}}}},
        "status": {"resources": {"cpu": "16", "memory": "64Gi", "nodes": "4"}}
    }))
    .unwrap();
    let by: BTreeMap<_, _> = pool
        .limits
        .iter()
        .map(|l| (l.resource.as_str(), l.at_limit()))
        .collect();
    assert_eq!(by["cpu"], Some(false));
    assert_eq!(by["memory"], Some(true));
    assert_eq!(pool.at_limit().len(), 1);
    assert_eq!(pool.taints, vec!["dedicated=burst:NoSchedule".to_owned()]);
    assert_eq!(pool.expire_after.as_deref(), Some("720h"));
    // usage not reported is unknown, not "below the limit"
    let blank = parse_node_pool(&json!({
        "metadata": {"name": "p", "resourceVersion": "1"}, "spec": {"limits": {"cpu": "4"}}
    }))
    .unwrap();
    assert_eq!(blank.limits[0].at_limit(), None);
}

#[test]
fn scaled_object_defaults_and_names_only() {
    // derived: KEDA ScaledObject spec (keda.sh/docs/2.16/reference/scaledobject-spec):
    // scaleTargetRef apiVersion defaults to apps/v1 and kind to Deployment (not re-fetched this
    // run; pending re-read). Trigger metadata values are never carried (rule D7): only keys.
    let so = parse_scaled_object(&json!({
        "metadata": {"name": "orders-worker", "namespace": "checkout", "resourceVersion": "12",
            "annotations": {"autoscaling.keda.sh/paused": "true"},
            "labels": {"kustomize.toolkit.fluxcd.io/name": "checkout"}},
        "spec": {"scaleTargetRef": {"name": "orders-worker"}, "minReplicaCount": 1, "maxReplicaCount": 20,
            "triggers": [
                {"type": "rabbitmq", "metadata": {"queueName": "TOPSECRET-VALUE", "host": "amqp://u:p@h"},
                 "authenticationRef": {"name": "orders-queue-auth"}},
                {"type": "prometheus", "metadata": {"threshold": "40"},
                 "authenticationRef": {"name": "prometheus-auth", "kind": "ClusterTriggerAuthentication"}}]},
        "status": {"hpaName": "keda-hpa-orders-worker",
            "externalMetricNames": ["s0-rabbitmq-orders"],
            "health": {"s0-rabbitmq-orders": {"numberOfFailures": 0, "status": "Happy"}},
            "conditions": [{"type": "Ready", "status": "True", "reason": "ScaledObjectReady", "message": "ok"}]}
    }))
    .unwrap();
    assert_eq!(so.target.api_version, "apps/v1");
    assert_eq!(so.target.kind, "Deployment");
    assert_eq!((so.min_replicas, so.max_replicas), (Some(1), Some(20)));
    assert_eq!(so.pause, KedaPause::Paused);
    assert_eq!(so.hpa_name.as_deref(), Some("keda-hpa-orders-worker"));
    assert_eq!(
        so.triggers[0].metadata_keys,
        vec!["host".to_owned(), "queueName".to_owned()]
    );
    assert_eq!(
        so.triggers[1].auth.as_ref().unwrap().kind,
        Known::Value(AuthKind::ClusterTriggerAuthentication)
    );
    assert_eq!(so.health[0].status, Known::Value(MetricHealthStatus::Happy));
    assert_eq!(
        so.condition("Ready").unwrap().status,
        Known::Value(CondState::True)
    );
    assert!(matches!(so.managed_by, crate::ManagedBy::Flux { .. }));
    let dump = serde_json::to_string(&so).unwrap();
    assert!(
        !dump.contains("TOPSECRET-VALUE") && !dump.contains("amqp://"),
        "{dump}"
    );
}

#[test]
fn trigger_authentication_keeps_names_and_keys_only() {
    // derived: KEDA authentication docs (keda.sh/docs/2.16/concepts/authentication): secretTargetRef
    // entries are {parameter, name, key}; env entries {parameter, name, containerName}; a vault or
    // cloud store is another spec field. Only names and keys are kept (rule D7).
    let ta = parse_trigger_auth(
        AuthKind::TriggerAuthentication,
        &json!({"metadata": {"name": "orders-queue-auth", "namespace": "checkout", "resourceVersion": "5"},
            "spec": {"secretTargetRef": [{"parameter": "host", "name": "orders-queue", "key": "host"}],
                     "hashiCorpVault": {"address": "https://vault.example.com"}}}),
    )
    .unwrap();
    assert_eq!(
        ta.sources,
        vec![
            AuthSource::Secret {
                parameter: "host".into(),
                secret: "orders-queue".into(),
                key: "host".into()
            },
            AuthSource::Other {
                field: "hashiCorpVault".into()
            },
        ]
    );
    assert!(
        !serde_json::to_string(&ta)
            .unwrap()
            .contains("vault.example.com")
    );
}

#[test]
fn used_by_follows_the_authentication_ref_and_scope() {
    // derived: a TriggerAuthentication is namespaced and a trigger's `authenticationRef` (kind
    // default TriggerAuthentication) finds it in the ScaledObject's own namespace only
    // (KEDA authentication docs).
    let so = |ns: &str| {
        parse_scaled_object(&json!({
            "metadata": {"name": "w", "namespace": ns, "resourceVersion": "1"},
            "spec": {"scaleTargetRef": {"name": "w"},
                "triggers": [{"type": "rabbitmq", "authenticationRef": {"name": "q-auth"}}]}
        }))
        .unwrap()
    };
    let ta = parse_trigger_auth(
        AuthKind::TriggerAuthentication,
        &json!({"metadata": {"name": "q-auth", "namespace": "a", "resourceVersion": "1"}, "spec": {}}),
    )
    .unwrap();
    let keda = KedaInputs {
        scaled_objects: vec![so("a"), so("b")],
        auths: vec![ta.clone()],
    };
    assert_eq!(
        keda.used_by(&ta),
        vec![("a".into(), "w".into(), "rabbitmq".into())]
    );
}

#[test]
fn vpa_ranges_join_policy_and_recommendation_by_container_name() {
    // derived: VPA v1 API (kubernetes/autoscaler vertical-pod-autoscaler types.go, read
    // 2026-11-30): containerPolicies[].containerName with mode Auto|Off; status.recommendation
    // .containerRecommendations[] carries lowerBound, target, upperBound as resource lists.
    let vpa = parse_vpa(&json!({
        "metadata": {"name": "fraud-score", "namespace": "payments", "resourceVersion": "7"},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "StatefulSet", "name": "fraud-score"},
            "updatePolicy": {"updateMode": "Initial"},
            "resourcePolicy": {"containerPolicies": [{"containerName": "metrics-agent", "mode": "Off"}]}},
        "status": {"recommendation": {"containerRecommendations": [
            {"containerName": "scorer",
             "lowerBound": {"cpu": "420m", "memory": "1800Mi"},
             "target": {"cpu": "760m", "memory": "2560Mi"},
             "upperBound": {"cpu": "1400m", "memory": "4Gi"}}]},
            "conditions": [{"type": "RecommendationProvided", "status": "True"}]}
    }))
    .unwrap();
    assert_eq!(vpa.update_mode, Some(Known::Value(VpaUpdateMode::Initial)));
    let scorer = vpa.containers.iter().find(|c| c.name == "scorer").unwrap();
    let cpu = scorer.cpu.as_ref().unwrap();
    assert_eq!(
        (cpu.lower, cpu.target, cpu.upper),
        (
            Some(Amount::Cpu(420)),
            Some(Amount::Cpu(760)),
            Some(Amount::Cpu(1400))
        )
    );
    // 2560Mi = 2560 * 1048576 bytes
    assert_eq!(
        scorer.memory.as_ref().unwrap().target,
        Some(Amount::Bytes(2560 * 1_048_576))
    );
    let off = vpa
        .containers
        .iter()
        .find(|c| c.name == "metrics-agent")
        .unwrap();
    assert_eq!(off.mode, Some(Known::Value(VpaContainerMode::Off)));
    assert!(off.cpu.is_none());
    // an unknown update mode is unsupported, not Auto
    let odd = parse_vpa(&json!({
        "metadata": {"name": "v", "namespace": "n", "resourceVersion": "1"},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "d"},
            "updatePolicy": {"updateMode": "Sometimes"}}
    }))
    .unwrap();
    assert!(matches!(odd.update_mode, Some(Known::Unsupported { .. })));
}

#[test]
fn a_missing_resource_version_is_refused_not_defaulted() {
    // derived: rule A5: a change binds to a resource version, so an object without one has no
    // exact form (same stance as the generic watcher, Wave 10 step 0).
    assert!(parse_node_pool(&json!({"metadata": {"name": "p"}})).is_err());
    assert!(parse_vpa(&json!({"metadata": {"name": "p", "namespace": "n"}})).is_err());
}

#[test]
fn scaling_families_name_their_crds() {
    // derived: a CRD is named `<plural>.<group>`; groups are keda.sh, karpenter.sh and
    // autoscaling.k8s.io (wave-11.md "Done when").
    for f in crate::OperatorFamily::SCALING {
        assert_eq!(f.crd_name(), format!("{}.{}", f.plural(), f.group()));
    }
    assert_eq!(
        crate::OperatorFamily::Vpa.crd_name(),
        "verticalpodautoscalers.autoscaling.k8s.io"
    );
    assert_eq!(crate::OperatorFamily::Keda.known_versions(), &["v1alpha1"]);
}

#[test]
fn scalable_kinds_match_group_and_kind_only() {
    // derived: `scaleTargetRef.apiVersion` is `group/version`; the kind lives in one group
    // (Kubernetes API reference). A kind from another group with a known name is not it.
    assert_eq!(
        ScalableKind::from_target("apps/v1", "Deployment"),
        Known::Value(ScalableKind::Deployment)
    );
    assert!(matches!(
        ScalableKind::from_target("example.com/v1", "Deployment"),
        Known::Unsupported { .. }
    ));
    assert!(matches!(
        ScalableKind::from_target("apps/v1", "DaemonSet"),
        Known::Unsupported { .. }
    ));
}
