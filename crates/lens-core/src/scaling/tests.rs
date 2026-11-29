//! Home rows, actions and history. Expected values are `derived` from the cited docs, the
//! approved mock's states (`design/mock/NOTES.md`, "Scaling and Secret sync") or rule text.

use super::*;
use crate::{ActionRisk, ContextId, Known, ManagedBy};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) fn wl(kind: ScalableKind, ns: &str, name: &str) -> WorkloadRef {
    WorkloadRef {
        kind,
        namespace: ns.to_owned(),
        name: name.to_owned(),
    }
}

pub(super) fn info(w: &WorkloadRef, ready: u32, status: u32, mg: ManagedBy) -> WorkloadInfo {
    WorkloadInfo {
        workload: w.clone(),
        resource_version: "100".to_owned(),
        spec_replicas: Some(status),
        status_replicas: status,
        ready_replicas: ready,
        managed_by: mg,
    }
}

pub(super) fn hpa(
    ns: &str,
    name: &str,
    target: (&str, &str),
    range: (u32, u32),
    now: (u32, u32),
) -> HpaDetail {
    HpaDetail {
        namespace: ns.to_owned(),
        name: name.to_owned(),
        resource_version: "55".to_owned(),
        target: TargetRef {
            api_version: "apps/v1".to_owned(),
            kind: target.0.to_owned(),
            name: target.1.to_owned(),
        },
        owners: vec![],
        min_replicas: Some(range.0),
        max_replicas: range.1,
        current_replicas: Some(now.0),
        desired_replicas: Some(now.1),
        last_scale_time: None,
        metrics: vec![],
        behavior: None,
        conditions: vec![],
    }
}

pub(super) fn cond(kind: HpaConditionType, status: crate::CondState, reason: &str) -> HpaCondition {
    HpaCondition {
        kind: Known::Value(kind),
        status: Known::Value(status),
        reason: reason.to_owned(),
        message: format!("{reason} message"),
    }
}

pub(super) fn empty_inputs() -> ScalingInputs {
    ScalingInputs {
        workloads: vec![],
        hpas: ToolRead::Read(vec![]),
        vpas: ToolRead::Read(vec![]),
        keda: ToolRead::Read(KedaInputs::default()),
        karpenter: ToolRead::Read(KarpenterInputs::default()),
        pending: vec![],
        events: ToolRead::Read(vec![]),
    }
}

#[test]
fn a_row_takes_current_desired_min_max_from_the_hpa() {
    // derived: mock "Scaling home" row for checkout-api (NOTES.md): scaler HPA, current 3,
    // desired 3, min 3, max 10, held at minimum because ScalingLimited is True with reason
    // TooFewReplicas (Kubernetes HPA docs, "Conditions", read 2026-11-30).
    let w = wl(ScalableKind::Deployment, "checkout", "checkout-api");
    let mut i = empty_inputs();
    i.workloads = vec![info(&w, 3, 3, ManagedBy::None)];
    let mut h = hpa(
        "checkout",
        "checkout-api",
        ("Deployment", "checkout-api"),
        (3, 10),
        (3, 3),
    );
    h.conditions = vec![
        cond(
            HpaConditionType::ScalingActive,
            crate::CondState::True,
            "ValidMetricFound",
        ),
        cond(
            HpaConditionType::ScalingLimited,
            crate::CondState::True,
            "TooFewReplicas",
        ),
    ];
    i.hpas = ToolRead::Read(vec![h]);
    let home = scaling_home(&i);
    let r = &home.rows[0];
    assert_eq!(
        (r.current, r.desired, r.min, r.max, r.ready),
        (3, Some(3), Some(3), Some(10), 3)
    );
    assert_eq!(r.status, RowStatus::HeldAtMinimum);
    assert_eq!(
        r.scalers,
        vec![Scaler {
            kind: ScalerKind::Hpa,
            name: "checkout-api".into()
        }]
    );
}

#[test]
fn status_precedence_pending_then_inactive_then_paused_then_limits() {
    // derived: the mock row orders-worker shows "3 pods pending" although its HPA is within
    // range; an HPA with ScalingActive False (no metrics server, `metrics=none` state) is shown
    // with the reason as reported, not as zero load.
    let w = wl(ScalableKind::Deployment, "checkout", "orders-worker");
    let mut i = empty_inputs();
    i.workloads = vec![info(&w, 2, 2, ManagedBy::None)];
    let mut h = hpa(
        "checkout",
        "h",
        ("Deployment", "orders-worker"),
        (1, 20),
        (2, 5),
    );
    h.conditions = vec![cond(
        HpaConditionType::ScalingActive,
        crate::CondState::False,
        "FailedGetResourceMetric",
    )];
    i.hpas = ToolRead::Read(vec![h]);
    let home = scaling_home(&i);
    assert!(
        matches!(&home.rows[0].status, RowStatus::NotActive { reason } if reason.starts_with("FailedGetResourceMetric"))
    );
    assert!(
        home.attention
            .iter()
            .any(|a| a.kind == AttentionKind::HpaNotActive)
    );
    i.pending = vec![PendingPod {
        namespace: "checkout".into(),
        name: "p1".into(),
        controller: Some(w.clone()),
        controller_path: "Pod to ReplicaSet to Deployment".into(),
        scheduled_reason: "Unschedulable".into(),
        scheduled_message: "0/4 nodes".into(),
    }];
    let home = scaling_home(&i);
    assert_eq!(home.rows[0].status, RowStatus::PendingPods { count: 1 });
    assert_eq!(home.rows[0].pending, 1);
}

#[test]
fn no_autoscaler_is_said_only_when_every_kind_could_be_read() {
    // derived: rule A1: "no scaler found" is not an answer when a scaler kind could not be read.
    // An absent KEDA or VPA CRD is an answer (nothing of that kind exists).
    let w = wl(ScalableKind::Deployment, "monitoring", "metrics-relay");
    let mut i = empty_inputs();
    i.workloads = vec![info(&w, 1, 1, ManagedBy::None)];
    i.keda = ToolRead::NotInstalled {
        crd: "scaledobjects.keda.sh".into(),
    };
    i.vpas = ToolRead::NotInstalled { crd: "x".into() };
    assert_eq!(scaling_home(&i).rows[0].status, RowStatus::NoAutoscaler);
    i.hpas = ToolRead::NotReadable {
        reason: "forbidden: horizontalpodautoscalers".into(),
    };
    assert!(matches!(
        scaling_home(&i).rows[0].status,
        RowStatus::Unknown { .. }
    ));
    // current and ready come from the workload when no HPA reports them
    assert_eq!(scaling_home(&i).rows[0].current, 1);
}

#[test]
fn the_home_names_each_tool_and_why_one_is_missing() {
    // derived: mock "Scaling home": four tools found or Not installed / Cannot list.
    let mut i = empty_inputs();
    i.karpenter = ToolRead::NotInstalled {
        crd: "nodepools.karpenter.sh".into(),
    };
    i.hpas = ToolRead::NotReadable {
        reason: "cannot list horizontalpodautoscalers".into(),
    };
    let home = scaling_home(&i);
    let by = |t: ScalingTool| {
        home.tools
            .iter()
            .find(|s| s.tool == t)
            .unwrap()
            .read
            .clone()
    };
    assert!(matches!(by(ScalingTool::Hpa), ToolRead::NotReadable { .. }));
    assert!(by(ScalingTool::Karpenter).is_not_installed());
    assert!(matches!(by(ScalingTool::Keda), ToolRead::Read(_)));
}

#[test]
fn a_paused_scaled_object_and_a_pool_at_its_limit_need_attention() {
    // derived: mock attention list: "ScaledObject orders-worker paused by the annotation" and
    // "NodePool general at its memory limit (64Gi of 64Gi)".
    let mut i = empty_inputs();
    let so = parse_scaled_object(&json!({
        "metadata": {"name": "orders-worker", "namespace": "checkout", "resourceVersion": "1",
            "annotations": {"autoscaling.keda.sh/paused": "true"}},
        "spec": {"scaleTargetRef": {"name": "orders-worker"}}
    }))
    .unwrap();
    let pool = parse_node_pool(&json!({
        "metadata": {"name": "general", "resourceVersion": "1"},
        "spec": {"limits": {"memory": "64Gi"}}, "status": {"resources": {"memory": "64Gi"}}
    }))
    .unwrap();
    i.keda = ToolRead::Read(KedaInputs {
        scaled_objects: vec![so],
        auths: vec![],
    });
    i.karpenter = ToolRead::Read(KarpenterInputs {
        pools: vec![pool],
        ..Default::default()
    });
    let home = scaling_home(&i);
    let kinds: Vec<_> = home.attention.iter().map(|a| a.kind).collect();
    assert!(kinds.contains(&AttentionKind::NodePoolAtLimit));
    assert!(kinds.contains(&AttentionKind::ScaledObjectPaused));
    assert_eq!(home.attention[0].detail, "general: memory 64Gi of 64Gi");
}

// ---- actions ----

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

#[test]
fn pin_replicas_names_the_hpa_its_owner_and_the_delivery_tool() {
    // derived: mock confirmation `#confirm=pin-replicas` (NOTES.md): "names the HPA (owned by the
    // ScaledObject) and the Flux chip that will override it"; the patch is a JSON merge patch on
    // spec.replicas of the Deployment (apps/v1, plural deployments).
    let w = wl(ScalableKind::Deployment, "checkout", "orders-worker");
    let mut i = empty_inputs();
    i.workloads = vec![info(
        &w,
        2,
        5,
        ManagedBy::Flux {
            kind: crate::FluxKind::Kustomization,
            name: "checkout".into(),
        },
    )];
    let mut h = hpa(
        "checkout",
        "keda-hpa-orders-worker",
        ("Deployment", "orders-worker"),
        (1, 20),
        (2, 5),
    );
    h.owners = vec![OwnerLink {
        api_version: "keda.sh/v1alpha1".into(),
        kind: "ScaledObject".into(),
        name: "orders-worker".into(),
        controller: true,
    }];
    i.hpas = ToolRead::Read(vec![h]);
    let who = overriders(&i, &w);
    assert_eq!(
        who,
        vec![
            Overrider::Hpa {
                name: "keda-hpa-orders-worker".into(),
                owned_by_scaled_object: Some("orders-worker".into())
            },
            Overrider::ManagedBy(ManagedBy::Flux {
                kind: crate::FluxKind::Kustomization,
                name: "checkout".into()
            }),
        ]
    );
    let p = pin_replicas(&ctx(), &w, Some(5), 8, &who);
    assert_eq!(p.patch, json!({"spec": {"replicas": 8}}));
    assert_eq!(
        (p.target.group.as_str(), p.target.plural.as_str()),
        ("apps", "deployments")
    );
    assert_eq!(p.risk, ActionRisk::Write);
    assert!(p.effect.contains("from 5 to 8"), "{}", p.effect);
    assert!(
        p.effect
            .contains("HPA keda-hpa-orders-worker, owned by ScaledObject orders-worker"),
        "{}",
        p.effect
    );
    assert!(
        p.effect
            .contains("Flux Kustomization checkout manages this workload"),
        "{}",
        p.effect
    );
}

#[test]
fn pin_to_zero_is_destructive_and_unreadable_hpas_are_said() {
    // derived: rule A4: scale to zero is destructive. Rule A1: when HPAs cannot be listed the
    // confirmation says whether an HPA overrides is unknown, never "no HPA".
    let w = wl(ScalableKind::StatefulSet, "payments", "fraud-score");
    let mut i = empty_inputs();
    i.hpas = ToolRead::NotReadable {
        reason: "forbidden".into(),
    };
    let who = overriders(&i, &w);
    assert!(matches!(who[0], Overrider::HpaUnknown { .. }));
    let p = pin_replicas(&ctx(), &w, None, 0, &who);
    assert_eq!(p.risk, ActionRisk::Destructive);
    assert!(p.effect.contains("could not be read"), "{}", p.effect);
    assert_eq!(p.target.plural, "statefulsets");
}

#[test]
fn pause_and_resume_write_and_remove_the_keda_annotations() {
    // derived: KEDA docs "Pausing autoscaling": set paused "true"; to unpause remove all pause
    // annotations. A JSON merge patch removes a key with null (RFC 7386).
    let flux = ManagedBy::Flux {
        kind: crate::FluxKind::Kustomization,
        name: "checkout".into(),
    };
    let pause = pause_scaled_object(&ctx(), "checkout", "orders-worker", &flux);
    assert_eq!(
        pause.patch,
        json!({"metadata": {"annotations": {"autoscaling.keda.sh/paused": "true"}}})
    );
    assert_eq!(
        (pause.target.group.as_str(), pause.target.plural.as_str()),
        ("keda.sh", "scaledobjects")
    );
    assert!(
        pause
            .effect
            .contains("Flux Kustomization checkout manages this object")
    );
    assert!(pause.controller_dependent);
    let resume = resume_scaled_object(&ctx(), "checkout", "orders-worker", &ManagedBy::None);
    assert_eq!(
        resume.patch,
        json!({"metadata": {"annotations": {"autoscaling.keda.sh/paused": null, "autoscaling.keda.sh/paused-replicas": null}}})
    );
    assert!(!resume.effect.contains("manages"));
}

#[test]
fn protect_and_unprotect_set_and_remove_do_not_disrupt() {
    // derived: Karpenter disruption docs: annotation karpenter.sh/do-not-disrupt "true" on the
    // Node blocks voluntary disruption; removing it allows it again. Node is cluster-scoped core v1.
    let on = protect(&ctx(), ProtectKind::Node, None, "node-1", true);
    assert_eq!(
        on.patch,
        json!({"metadata": {"annotations": {"karpenter.sh/do-not-disrupt": "true"}}})
    );
    assert_eq!(
        (
            on.target.group.as_str(),
            on.target.plural.as_str(),
            on.target.namespace.clone()
        ),
        ("", "nodes", None)
    );
    let off = protect(
        &ctx(),
        ProtectKind::Pod,
        Some("payments"),
        "fraud-score-0",
        false,
    );
    assert_eq!(
        off.patch,
        json!({"metadata": {"annotations": {"karpenter.sh/do-not-disrupt": null}}})
    );
    assert_eq!(off.target.namespace.as_deref(), Some("payments"));
}

// ---- history ----

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
}

#[test]
fn history_states_gaps_as_unknown_and_never_fills_them() {
    // derived: wave-11.md "Replica history": what the app observed while open, gaps stated as
    // unknown; mock `csub=history`: a dropped watch is a gap that closes when observing resumes.
    let mut r = ReplicaRecorder::new(100, Duration::from_mins(5));
    let c = ctx();
    let w = wl(ScalableKind::Deployment, "checkout", "orders-worker");
    r.observe(&c, &w, t(0), Some(2), 2);
    r.mark_unobserved(&c, t(60), &GapReason::WatchDropped);
    r.mark_unobserved(&c, t(90), &GapReason::WatchDropped); // already open: unchanged
    assert!(matches!(
        r.history(&c, &w).entries.last(),
        Some(HistoryEntry::Gap { to: None, .. })
    ));
    r.observe(&c, &w, t(300), Some(5), 2);
    let h = r.history(&c, &w);
    assert_eq!(h.entries.len(), 3);
    assert_eq!(
        h.entries[1],
        HistoryEntry::Gap {
            from: t(0),
            to: Some(t(300)),
            reason: GapReason::WatchDropped
        }
    );
    assert_eq!(
        h.entries[2],
        HistoryEntry::Sample {
            at: t(300),
            desired: Some(5),
            ready: 2
        }
    );
    assert_eq!(h.label, HISTORY_LABEL);
}

#[test]
fn a_long_silence_between_samples_is_an_unknown_gap() {
    // derived: more than `max_silence` (here 5 minutes) between two samples was not observed.
    let mut r = ReplicaRecorder::new(100, Duration::from_mins(5));
    let (c, w) = (ctx(), wl(ScalableKind::Deployment, "n", "d"));
    r.observe(&c, &w, t(0), None, 1);
    r.observe(&c, &w, t(240), None, 1);
    assert_eq!(r.history(&c, &w).entries.len(), 2);
    r.observe(&c, &w, t(240 + 301), None, 1);
    let e = r.history(&c, &w).entries;
    assert_eq!(
        e[2],
        HistoryEntry::Gap {
            from: t(240),
            to: Some(t(541)),
            reason: GapReason::NoSample
        }
    );
}

#[test]
fn history_is_bounded_and_says_how_much_was_dropped_and_is_per_context() {
    // derived: rule D3: nothing is lost silently; memory is bounded.
    let mut r = ReplicaRecorder::new(3, Duration::from_hours(1));
    let (c, w) = (ctx(), wl(ScalableKind::Deployment, "n", "d"));
    for s in 0..5 {
        r.observe(&c, &w, t(s * 10), None, 1);
    }
    let h = r.history(&c, &w);
    assert_eq!((h.entries.len(), h.dropped), (3, 2));
    // another context's drop does not touch this series
    r.mark_unobserved(
        &ContextId("other".into()),
        t(100),
        &GapReason::ContextClosed,
    );
    assert_eq!(r.history(&c, &w).entries.len(), 3);
    assert_eq!(r.history(&ContextId("other".into()), &w).entries.len(), 0);
}
