//! Wave 10 (10a to 10c): Argo CD, Flux and Argo Rollouts reads and actions against a real cluster.
//! Expected values are derived from `e2e/scenario/30-delivery-crds.yaml` and `31-delivery.yaml`
//! (hand-written minimal CRDs; no operator runs) and from the Kubernetes API concepts (a merge
//! patch carrying `metadata.resourceVersion` is conditional; `status` is written through the
//! status subresource). The test writes status where a controller would; what a real controller
//! then does is `pending` (decision P3) and is never asserted. Where the cluster contradicts
//! what kubecortex-api assumes, the test states the derived expectation and fails.

use kubecortex_api::{DeliveryPrepareError, MappedWatch};
use kubecortex_core::{
    ActionOutcome, ArgoAppRow, ArgoHealth, ArgoSync, FluxResourceKind, ManagedBy, ObjectRef,
    OperatorFamily, OperatorPresence, QueryResult, RECONCILE_ANNOTATION, RefreshKind, Reported,
    ResourceKind, RolloutAction, RolloutPhase, StepState, SyncOptions,
};
use kubecortex_e2e::scenario::DELIVERY;
use kubecortex_e2e::{Harness, await_ticket, eventually, text_of};
use std::time::Duration;

fn value<T: std::fmt::Debug>(r: QueryResult<T>) -> T {
    match r {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
            panic!("expected a value: {other:?}")
        }
    }
}

fn kubectl_ok(h: &Harness, args: &[&str]) -> String {
    let out = h.kubectl(args);
    assert!(out.status.success(), "{}", text_of(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn status_patch(h: &Harness, kind: &str, name: &str, body: &str) {
    kubectl_ok(
        h,
        &[
            "-n",
            DELIVERY,
            "patch",
            kind,
            name,
            "--subresource=status",
            "--type=merge",
            "-p",
            body,
        ],
    );
}

fn app_rows(
    watch: &MappedWatch<kubecortex_core::CustomObject, ArgoAppRow>,
    ok: impl Fn(&[ArgoAppRow]) -> bool,
) -> Vec<ArgoAppRow> {
    eventually(
        "the Argo CD application rows",
        Duration::from_secs(60),
        || match watch.latest().as_deref() {
            Some(QueryResult::Value(s)) if ok(&s.value) => Ok(s.value.clone()),
            other => Err(format!("{other:?}")),
        },
    )
}

#[test]
fn the_hand_written_crds_are_installed_and_a_missing_kind_is_not_installed() {
    // derived: 30-delivery-crds.yaml installs Application, Rollout, AnalysisRun at v1alpha1 and
    // Kustomization at v1, and no HelmRelease CRD. Each family's probe CRD is therefore
    // Installed with exactly that version, and HelmRelease is NotInstalled (rule A1).
    let h = Harness::connect();
    let presence = value(await_ticket(h.api.operator_presence(&h.context)));
    for status in presence {
        match status.presence {
            OperatorPresence::Installed { served_versions } => {
                let want = match status.family {
                    // 22-esync-crds.yaml serves v1 only.
                    OperatorFamily::Flux | OperatorFamily::ExternalSecrets => "v1",
                    OperatorFamily::ArgoCd | OperatorFamily::ArgoRollouts => "v1alpha1",
                    // operator_presence reports OperatorFamily::ALL only; the scaling
                    // families come from scaling presence, so seeing one here is a bug.
                    OperatorFamily::Keda | OperatorFamily::Karpenter | OperatorFamily::Vpa => {
                        panic!("{:?} is not a delivery family", status.family)
                    }
                };
                assert_eq!(
                    served_versions,
                    vec![want.to_owned()],
                    "{:?}",
                    status.family
                );
            }
            other => panic!("{:?} should be installed: {other:?}", status.family),
        }
    }
    let kinds = value(await_ticket(h.api.delivery_kinds(
        &h.context,
        vec![
            FluxResourceKind::Kustomization.probe(),
            FluxResourceKind::HelmRelease.probe(),
        ],
    )));
    assert!(matches!(
        kinds[0].presence,
        OperatorPresence::Installed { .. }
    ));
    assert!(
        matches!(kinds[1].presence, OperatorPresence::NotInstalled { .. }),
        "{:?}",
        kinds[1]
    );
}

#[test]
fn an_application_status_written_through_the_subresource_reaches_the_watch() {
    // derived: the Application `shop` has no status. After the test writes health Degraded and
    // sync OutOfSync through the status subresource, the watch shows exactly those, and the
    // detail reads the same object fresh.
    let h = Harness::connect();
    let watch = h.api.watch_argo_apps(&h.context, Harness::ns(DELIVERY));
    let first = app_rows(&watch, |r| r.iter().any(|a| a.name == "shop"));
    assert_eq!(
        first[0].health,
        Reported::Absent,
        "no status yet: nothing is guessed"
    );
    status_patch(
        &h,
        "application",
        "shop",
        r#"{"status":{"health":{"status":"Degraded"},"sync":{"status":"OutOfSync","revision":"abc1234"}}}"#,
    );
    let rows = app_rows(&watch, |r| {
        r.iter()
            .any(|a| a.health == Reported::Value(ArgoHealth::Degraded))
    });
    assert_eq!(rows[0].sync, Reported::Value(ArgoSync::OutOfSync));
    let detail = value(await_ticket(
        h.api.get_argo_app(&h.context, DELIVERY, "shop"),
    ));
    assert_eq!(detail.row.health, Reported::Value(ArgoHealth::Degraded));
}

#[test]
fn a_sync_lands_bound_to_the_shown_version_and_a_moved_object_is_a_conflict() {
    // derived: Kubernetes API concepts, "Resource versions": a patch carrying
    // metadata.resourceVersion is applied only if the object is still at it (409 otherwise).
    // The confirmed sync adds `operation.sync`; the stale one changes nothing (rule A5).
    let h = Harness::connect();
    let plan =
        await_ticket(
            h.api
                .prepare_argo_sync(&h.context, DELIVERY, "shop", SyncOptions::default()),
        )
        .expect("prepared");
    assert!(
        matches!(plan.plan.dry_run(), kubecortex_core::DryRun::Accepted { .. }),
        "{:?}",
        plan.plan.dry_run()
    );
    let shown = plan.plan.resource_version().to_owned();
    let outcome = await_ticket(h.api.confirm_delivery(plan, Default::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let prune = kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "get",
            "application",
            "shop",
            "-o",
            "jsonpath={.operation.sync.prune}",
        ],
    );
    assert_eq!(prune, "false");
    // The object moved on (no controller clears `operation`, so a second sync is refused by the
    // engine from the object itself); a refresh bound to the old version must conflict.
    let stale =
        await_ticket(
            h.api
                .prepare_argo_refresh(&h.context, DELIVERY, "shop", RefreshKind::Normal),
        )
        .expect("prepared");
    kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "annotate",
            "application",
            "shop",
            "moved=yes",
            "--overwrite",
        ],
    );
    let outcome = await_ticket(h.api.confirm_delivery(stale, Default::default()));
    assert!(
        matches!(outcome, ActionOutcome::Conflict { .. }),
        "{outcome:?}"
    );
    assert_ne!(shown, "");
    let refresh = kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "get",
            "application",
            "shop",
            "-o",
            "jsonpath={.metadata.annotations.argocd\\.argoproj\\.io/refresh}",
        ],
    );
    assert_eq!(refresh, "", "the stale refresh changed nothing");
}

#[test]
fn a_flux_reconcile_sets_the_annotation_and_a_suspended_one_is_refused() {
    // derived: the Flux docs' `reconcile.fluxcd.io/requestedAt` annotation (pending re-read).
    // The Kustomization `apps` is not suspended, so the request lands; after the test sets
    // spec.suspend it is refused from the object itself, with nothing sent.
    let h = Harness::connect();
    let plan = await_ticket(h.api.prepare_flux_reconcile(
        &h.context,
        FluxResourceKind::Kustomization,
        DELIVERY,
        "apps",
    ))
    .expect("prepared");
    let outcome = await_ticket(h.api.confirm_delivery(plan, Default::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let jsonpath = format!(
        "jsonpath={{.metadata.annotations.{}}}",
        RECONCILE_ANNOTATION.replace('.', "\\.")
    );
    let stamp = kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "get",
            "kustomization",
            "apps",
            "-o",
            &jsonpath,
        ],
    );
    assert!(stamp.ends_with('Z'), "{stamp}");
    kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "patch",
            "kustomization",
            "apps",
            "--type=merge",
            "-p",
            r#"{"spec":{"suspend":true}}"#,
        ],
    );
    let refused = await_ticket(h.api.prepare_flux_reconcile(
        &h.context,
        FluxResourceKind::Kustomization,
        DELIVERY,
        "apps",
    ));
    assert!(
        matches!(refused, Err(DeliveryPrepareError::Refused(_))),
        "{refused:?}"
    );
    kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "patch",
            "kustomization",
            "apps",
            "--type=merge",
            "-p",
            r#"{"spec":{"suspend":false}}"#,
        ],
    );
}

#[test]
fn a_rollout_promote_clears_the_pause_through_the_status_subresource_only() {
    // derived: the Rollout `web` has three canary steps. The test writes phase Paused,
    // currentStepIndex 1 and a CanaryPauseStep pause condition through the status subresource.
    // Promote is one patch of `status.pauseConditions` to the status subresource: afterwards the
    // condition is gone and `spec` is exactly as in 31-delivery.yaml (replicas 3).
    let h = Harness::connect();
    status_patch(
        &h,
        "rollout",
        "web",
        r#"{"status":{"phase":"Paused","currentStepIndex":1,"pauseConditions":[{"reason":"CanaryPauseStep"}]}}"#,
    );
    let detail = value(await_ticket(h.api.get_rollout(&h.context, DELIVERY, "web")));
    assert_eq!(detail.row.phase, Reported::Value(RolloutPhase::Paused));
    assert_eq!(detail.steps[1].state, StepState::PausedHere);
    let plan =
        await_ticket(
            h.api
                .prepare_rollout(&h.context, DELIVERY, "web", RolloutAction::Promote),
        )
        .expect("prepared");
    assert!(
        matches!(plan.plan.dry_run(), kubecortex_core::DryRun::Accepted { .. }),
        "{:?}",
        plan.plan.dry_run()
    );
    let outcome = await_ticket(h.api.confirm_delivery(plan, Default::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let pause = kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "get",
            "rollout",
            "web",
            "-o",
            "jsonpath={.status.pauseConditions}",
        ],
    );
    assert_eq!(pause, "");
    let replicas = kubectl_ok(
        &h,
        &[
            "-n",
            DELIVERY,
            "get",
            "rollout",
            "web",
            "-o",
            "jsonpath={.spec.replicas}",
        ],
    );
    assert_eq!(replicas, "3");
}

#[test]
fn managed_by_reads_the_tracking_annotation_and_says_the_tracking_method_is_unknown() {
    // derived: `managed-config` carries argocd.argoproj.io/tracking-id naming application `shop`;
    // no argocd-cm exists in this cluster, so the tracking method is Unknown with a reason.
    let h = Harness::connect();
    let object = ObjectRef {
        context: h.context.clone(),
        namespace: Some(DELIVERY.to_owned()),
        kind: ResourceKind::ConfigMap,
        name: "managed-config".to_owned(),
    };
    let reading = value(await_ticket(h.api.workload_managed_by(&object)));
    assert_eq!(
        reading.managed_by,
        ManagedBy::ArgoCd {
            app: "shop".to_owned()
        }
    );
    let tracking = value(await_ticket(h.api.argo_tracking(&h.context)));
    assert!(
        matches!(tracking, kubecortex_core::TrackingKnowledge::Unknown { .. }),
        "{tracking:?}"
    );
}
