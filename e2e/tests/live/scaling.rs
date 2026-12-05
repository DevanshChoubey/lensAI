//! Wave 11 (scaling) against a real cluster. Expected values are derived from
//! `e2e/scenario/31-scaling.yaml` (a Deployment with a real HPA, hand-written KEDA, VPA and
//! Karpenter objects) and the Kubernetes HPA, KEDA, VPA and Karpenter references. No operator
//! runs, so what a controller does with a pause, a pin or a do-not-disrupt mark is `pending`
//! (decision P3): the tests check what the API server holds after each confirmed patch.

use kubecortex_core::{
    ActionOutcome, CondState, DryRun, HpaConditionType, HpaMetricKind, Known, LinkState,
    ProtectKind, QueryErrorKind, QueryResult, ScalableKind, ScalingInputs, ToolRead, WorkloadRef,
    scaling_chain,
};
use kubecortex_e2e::scenario::{NODE, SCALE};
use kubecortex_e2e::{Harness, WAIT, await_ticket, eventually, text_of};
use std::time::Duration;

fn inputs(h: &Harness) -> ScalingInputs {
    match await_ticket(h.api.scaling_inputs(&h.context)) {
        QueryResult::Value(s) => s.value,
        other => panic!("expected scaling inputs: {other:?}"),
    }
}

fn orders() -> WorkloadRef {
    WorkloadRef {
        kind: ScalableKind::Deployment,
        namespace: SCALE.to_owned(),
        name: "orders-worker".to_owned(),
    }
}

fn kubectl_ok(h: &Harness, args: &[&str]) -> String {
    let out = h.kubectl(args);
    assert!(out.status.success(), "{}", text_of(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_hpa_is_read_with_both_metric_types_and_no_current_value_without_a_metrics_server() {
    // derived: 31-scaling.yaml: HPA orders-worker targets Deployment orders-worker, min 2 max 8,
    // a Resource cpu Utilization 70 metric and an External orders_lag AverageValue 30 metric
    // (selector queue=orders), and scaleDown behaviour (window 300, Percent 10 per 60s).
    // kind ships no metrics server, so status.currentMetrics has no entry: NotReported, never
    // zero. Once the controller has looked, ScalingActive is False (HPA task page:
    // FailedGetResourceMetric / FailedGetExternalMetric).
    let h = Harness::connect();
    let hpa = eventually("the HPA's first evaluation", WAIT, || {
        let i = inputs(&h);
        let Some(all) = i.hpas.value() else {
            return Err(format!("{:?}", i.hpas));
        };
        let found = all
            .iter()
            .find(|x| x.namespace == SCALE && x.name == "orders-worker")
            .cloned();
        match found {
            Some(x) if x.condition(HpaConditionType::ScalingActive).is_some() => Ok(x),
            Some(_) => Err("no conditions yet".to_owned()),
            None => Err("the HPA is not listed".to_owned()),
        }
    });
    assert_eq!((hpa.min_replicas, hpa.max_replicas), (Some(2), 8));
    assert!(hpa.target.points_at(SCALE, &orders()));
    assert_eq!(
        hpa.metrics
            .iter()
            .map(|m| m.kind.clone())
            .collect::<Vec<_>>(),
        vec![
            Known::Value(HpaMetricKind::Resource),
            Known::Value(HpaMetricKind::External)
        ]
    );
    assert_eq!(
        hpa.metrics[1].identity.selector.as_deref(),
        Some("queue=orders")
    );
    assert!(
        hpa.metrics
            .iter()
            .all(|m| matches!(m.current, kubecortex_core::HpaCurrent::NotReported { .. }))
    );
    let active = hpa.condition(HpaConditionType::ScalingActive).unwrap();
    assert_eq!(active.status, Known::Value(CondState::False));
    assert_eq!(
        hpa.behavior
            .as_ref()
            .and_then(|b| b.scale_down.as_ref())
            .and_then(|r| r.stabilization_window_seconds),
        Some(300)
    );
}

#[test]
fn keda_vpa_and_karpenter_objects_are_read_and_no_secret_value_is_carried() {
    // derived: 31-scaling.yaml: ScaledObject fraud-score (target Deployment fraud-score by KEDA's
    // documented default apps/v1 Deployment, min 1 max 4, one rabbitmq trigger with
    // authenticationRef queue-auth), TriggerAuthentication queue-auth naming Secret
    // queue-credentials key connection-string, VPA orders-worker (updateMode Off), NodePool
    // burst-e2e with limits cpu 100 and memory 128Gi.
    let h = Harness::connect();
    let i = inputs(&h);
    let keda = i.keda.value().unwrap_or_else(|| panic!("{:?}", i.keda));
    let so = keda
        .scaled_objects
        .iter()
        .find(|s| s.name == "fraud-score")
        .expect("ScaledObject listed");
    assert_eq!((so.min_replicas, so.max_replicas), (Some(1), Some(4)));
    assert_eq!(so.triggers.len(), 1);
    let auth = keda
        .auths
        .iter()
        .find(|a| a.name == "queue-auth")
        .expect("TriggerAuthentication listed");
    assert_eq!(keda.used_by(auth).len(), 1);
    let rendered = format!("{keda:?} {:?}", i.karpenter);
    assert!(
        !rendered.contains("CANARY-scale-secret"),
        "a secret value reached the inputs"
    );
    let vpas = i.vpas.value().unwrap_or_else(|| panic!("{:?}", i.vpas));
    assert!(
        vpas.iter()
            .any(|v| v.name == "orders-worker" && v.target.points_at(SCALE, &orders()))
    );
    let k = i
        .karpenter
        .value()
        .unwrap_or_else(|| panic!("{:?}", i.karpenter));
    let pool = k
        .pools
        .iter()
        .find(|p| p.name == "burst-e2e")
        .expect("NodePool listed");
    assert_eq!(pool.limits.len(), 2);
    // no NodeClaim exists, so none can be linked: the chain says so instead of guessing
    let chain = scaling_chain(&i, &orders());
    assert!(!matches!(chain.links[4], LinkState::Established { .. }));
}

#[test]
fn a_real_unschedulable_pod_is_listed_with_the_schedulers_words_and_no_invented_owner() {
    // derived: 10-payments.yaml: pod payments/pending-big asks for 512 CPUs and 1Ti, so the
    // scheduler marks it PodScheduled=False, reason Unschedulable. It is a bare pod (no owner
    // reference), so its owner chain cannot resolve: controller None, never a guess by name.
    let h = Harness::connect();
    let pod = eventually("pending-big to be unschedulable", WAIT, || {
        inputs(&h)
            .pending
            .into_iter()
            .find(|p| p.name == "pending-big")
            .ok_or_else(|| "not listed yet".to_owned())
    });
    assert_eq!(pod.scheduled_reason, "Unschedulable");
    assert!(
        pod.controller.is_none() && pod.controller_path.contains("no controller"),
        "{}",
        pod.controller_path
    );
}

#[test]
fn pin_replicas_is_dry_run_bound_to_the_shown_version_and_names_the_hpa() {
    // derived: 31-scaling.yaml: Deployment orders-worker starts at 2 replicas and HPA
    // orders-worker targets it, so the confirmation names that HPA. The patch sets
    // spec.replicas bound to the resource version shown (rule A5). With no metrics server the
    // HPA cannot compute a count, so it does not undo the pin during this test; whether an HPA
    // overrides a pin in general is the controller's behaviour and stays pending.
    let h = Harness::connect();
    let shown = inputs(&h);
    let plan =
        await_ticket(h.api.prepare_pin_replicas(&h.context, &shown, &orders(), 3)).expect("plan");
    assert!(
        matches!(plan.dry_run(), DryRun::Accepted { .. }),
        "{:?}",
        plan.dry_run()
    );
    assert!(
        plan.effect().contains("HPA orders-worker"),
        "{}",
        plan.effect()
    );
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let got = kubectl_ok(
        &h,
        &[
            "-n",
            SCALE,
            "get",
            "deployment",
            "orders-worker",
            "-o",
            "jsonpath={.spec.replicas}",
        ],
    );
    assert_eq!(got, "3");
    // put it back, from a fresh read
    let shown = inputs(&h);
    let plan =
        await_ticket(h.api.prepare_pin_replicas(&h.context, &shown, &orders(), 2)).expect("plan");
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
}

#[test]
fn a_pin_prepared_at_an_old_version_is_a_conflict_not_a_retry() {
    // derived: API concepts, resourceVersion precondition: a merge patch carrying a stale
    // metadata.resourceVersion is answered 409. Rule A5: reported, never retried. The version
    // moves because the test annotates the Deployment after the read.
    let h = Harness::connect();
    let shown = inputs(&h);
    kubectl_ok(
        &h,
        &[
            "-n",
            SCALE,
            "annotate",
            "deployment",
            "fraud-score",
            "kubecortex-e2e/touched=1",
            "--overwrite",
        ],
    );
    let fraud = WorkloadRef {
        name: "fraud-score".into(),
        ..orders()
    };
    let plan =
        await_ticket(h.api.prepare_pin_replicas(&h.context, &shown, &fraud, 2)).expect("plan");
    match plan.dry_run() {
        DryRun::Rejected(e) => assert_eq!(e.kind, QueryErrorKind::Conflict),
        other => panic!("expected a rejected dry run: {other:?}"),
    }
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(
        matches!(outcome, ActionOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(
        kubectl_ok(
            &h,
            &[
                "-n",
                SCALE,
                "get",
                "deployment",
                "fraud-score",
                "-o",
                "jsonpath={.spec.replicas}"
            ]
        ),
        "1"
    );
}

#[test]
fn keda_pause_and_resume_write_and_remove_the_annotations() {
    // derived: KEDA docs: annotation autoscaling.keda.sh/paused: "true" pauses a ScaledObject;
    // removing it resumes. No KEDA runs here, so only the annotation is checked; the scaler's
    // reaction is pending.
    let h = Harness::connect();
    let shown = inputs(&h);
    let plan = await_ticket(h.api.prepare_pause_scaled_object(
        &h.context,
        &shown,
        SCALE,
        "fraud-score",
        true,
    ))
    .expect("plan");
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let paused = kubectl_ok(
        &h,
        &[
            "-n",
            SCALE,
            "get",
            "scaledobject",
            "fraud-score",
            "-o",
            r"jsonpath={.metadata.annotations.autoscaling\.keda\.sh/paused}",
        ],
    );
    assert_eq!(paused, "true");
    let shown = inputs(&h);
    let so = shown
        .keda
        .value()
        .and_then(|k| k.scaled_objects.iter().find(|s| s.name == "fraud-score"))
        .expect("listed");
    assert!(so.pause.is_paused());
    let plan = await_ticket(h.api.prepare_pause_scaled_object(
        &h.context,
        &shown,
        SCALE,
        "fraud-score",
        false,
    ))
    .expect("plan");
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let after = kubectl_ok(
        &h,
        &[
            "-n",
            SCALE,
            "get",
            "scaledobject",
            "fraud-score",
            "-o",
            r"jsonpath={.metadata.annotations.autoscaling\.keda\.sh/paused}",
        ],
    );
    assert_eq!(after, "");
}

#[test]
fn protect_and_unprotect_a_node_set_and_remove_do_not_disrupt() {
    // derived: Karpenter docs: annotation karpenter.sh/do-not-disrupt: "true" on a node blocks
    // voluntary disruption. kind has no Karpenter, so only the annotation is checked.
    let h = Harness::connect();
    assert!(
        matches!(inputs(&h).karpenter, ToolRead::Read(_)),
        "30-scaling-crds.yaml makes Karpenter readable"
    );
    let shown = inputs(&h);
    let plan =
        await_ticket(
            h.api
                .prepare_protect(&h.context, &shown, ProtectKind::Node, NODE, true),
        )
        .expect("plan");
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let shown = inputs(&h);
    let mark = shown
        .karpenter
        .value()
        .and_then(|k| k.nodes.iter().find(|n| n.node == NODE))
        .expect("node listed");
    assert_eq!(mark.protection, kubecortex_core::Protection::Protected);
    let plan =
        await_ticket(
            h.api
                .prepare_protect(&h.context, &shown, ProtectKind::Node, NODE, false),
        )
        .expect("plan");
    let outcome = await_ticket(h.api.confirm_merge_patch(plan, lens_api_confirmation()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    eventually("the annotation to be gone", Duration::from_secs(10), || {
        let now = inputs(&h);
        match now
            .karpenter
            .value()
            .and_then(|k| k.nodes.iter().find(|n| n.node == NODE))
        {
            Some(n) if n.protection == kubecortex_core::Protection::NotProtected => Ok(()),
            other => Err(format!("{other:?}")),
        }
    });
}

fn lens_api_confirmation() -> kubecortex_api::Confirmation {
    kubecortex_api::Confirmation::default()
}
