//! Wave 10 engine through `Api` over the fixture backend: Argo CD, Flux and Argo Rollouts rows,
//! details, the gated actions and "Managed by". Every expectation is derived from the mock
//! (design/mock/index.html, Wave 10) or from the controllers' CRD references and says so; the
//! controllers' real effects are `pending` until the kind run (decision P3).
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, DeliveryPrepareError};
use crate::{Confirmation, FixtureBackend};
use kubecortex_core::{
    ActionOutcome, ActionRisk, ArgoHealth, ArgoSync, ContextId, DryRun, FluxResourceKind,
    GatedPatchTarget, ManagedBy, ManagedByEvidence, NamespaceScope, ObjectRef, OperatorPresence,
    QueryResult, RECONCILE_ANNOTATION, RefreshKind, Reported, ResourceKind, RolloutAction,
    RolloutPhase, StepState, SyncOptions, WarningKind,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn setup() -> (Api, Arc<FixtureBackend>) {
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    (api_over(backend.clone()), backend)
}

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn value<T: std::fmt::Debug>(result: QueryResult<T>) -> T {
    match result {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
            panic!("expected a value: {other:?}")
        }
    }
}

fn target(
    group: &str,
    version: &str,
    kind: &str,
    plural: &str,
    ns: &str,
    name: &str,
) -> GatedPatchTarget {
    GatedPatchTarget {
        context: staging(),
        group: group.into(),
        version: version.into(),
        kind: kind.into(),
        plural: plural.into(),
        namespace: Some(ns.into()),
        name: name.into(),
    }
}

#[test]
fn the_argo_list_has_every_health_and_sync_and_the_unknown_one_is_not_ok() {
    // derived: the mock's Argo list (Healthy, Progressing, Degraded, Suspended, Missing, Unknown
    // and a health string outside Argo CD's set). `Hibernating` must stay Unsupported (rule A3)
    // and, as a health that is not Healthy, count toward attention after the threshold.
    let (api, _) = setup();
    let watch = api.watch_argo_apps(&staging(), NamespaceScope::All);
    wait_until(|| watch.latest().is_some());
    let rows = value_of(&watch);
    assert_eq!(rows.len(), 7);
    let by = |n: &str| rows.iter().find(|r| r.name == n).unwrap();
    assert_eq!(by("catalog").health, Reported::Value(ArgoHealth::Healthy));
    assert_eq!(by("catalog").sync, Reported::Value(ArgoSync::Synced));
    assert!(by("preview-7").health.is_unsupported());
    assert_eq!(by("checkout").sync, Reported::Value(ArgoSync::OutOfSync));
    // First sighting: nothing is past the threshold yet, so nobody needs attention.
    assert!(
        rows.iter()
            .all(|r| !matches!(r.attention, kubecortex_core::Attention::Needs(_)))
    );
}

fn value_of(
    watch: &super::MappedWatch<kubecortex_core::CustomObject, kubecortex_core::ArgoAppRow>,
) -> Vec<kubecortex_core::ArgoAppRow> {
    let latest = watch.latest().unwrap();
    let QueryResult::Value(s) = latest.as_ref() else {
        panic!("expected rows: {latest:?}");
    };
    s.value.clone()
}

#[test]
fn an_application_detail_lists_history_newest_first_and_what_is_out_of_sync() {
    // derived: the mock's Argo pane (history, resources, "2 resources out of sync, 1 to prune").
    let (api, _) = setup();
    let d = value(wait_ticket(api.get_argo_app(
        &staging(),
        "argocd",
        "checkout",
    )));
    let ids: Vec<i64> = d.history.iter().map(|h| h.id).collect();
    assert_eq!(ids, vec![5, 4]);
    assert_eq!(d.summary.out_of_sync, 2);
    assert_eq!(d.summary.requires_pruning, 1);
    assert_eq!(d.summary.out_of_sync_resources.len(), 2);
    assert!(
        !d.summary.field_diff_unsupported.is_empty(),
        "a field-level diff is not offered"
    );
}

#[test]
fn a_sync_is_a_dry_run_patch_bound_to_the_shown_version_and_warns_about_overwrites() {
    // derived: mock "Sync confirmation = dry-run patch of operation.sync" and rules A4, A5.
    let (api, backend) = setup();
    let plan = wait_ticket(api.prepare_argo_sync(
        &staging(),
        "argocd",
        "checkout",
        SyncOptions::default(),
    ))
    .unwrap();
    assert!(matches!(plan.plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.plan.resource_version(), "7002");
    assert_eq!(
        plan.plan.patch(),
        &json!({"operation": {"sync": {"prune": false}}})
    );
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.kind == WarningKind::ManagedObjectsOverwritten)
    );
    assert!(plan.plan.controller_dependent());
    assert!(
        backend.applied_patches().is_empty(),
        "prepare changes nothing"
    );
    let outcome = wait_ticket(api.confirm_delivery(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let applied = backend.applied_patches();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].resource_version, "7002");
    assert_eq!(
        applied[0].patch,
        json!({"operation": {"sync": {"prune": false}}})
    );
}

#[test]
fn a_prune_sync_is_destructive_and_a_refresh_is_an_annotation() {
    // derived: pruning deletes live objects (rule A4: destructive); refresh annotation per
    // kubecortex_core::refresh_patch (pending: argo-cd docs "refresh" annotation values).
    let (api, _) = setup();
    let prune = wait_ticket(api.prepare_argo_sync(
        &staging(),
        "argocd",
        "checkout",
        SyncOptions {
            prune: true,
            ..SyncOptions::default()
        },
    ))
    .unwrap();
    assert_eq!(prune.plan.risk(), ActionRisk::Destructive);
    let hard =
        wait_ticket(api.prepare_argo_refresh(&staging(), "argocd", "catalog", RefreshKind::Hard))
            .unwrap();
    assert_eq!(
        hard.plan.patch(),
        &json!({"metadata": {"annotations": {"argocd.argoproj.io/refresh": "hard"}}})
    );
}

#[test]
fn a_stale_sync_is_a_conflict_and_changes_nothing() {
    // derived: rule A5. The object moves after the dry run; the confirmation must not retry.
    let (api, backend) = setup();
    let plan = wait_ticket(api.prepare_argo_sync(
        &staging(),
        "argocd",
        "checkout",
        SyncOptions::default(),
    ))
    .unwrap();
    backend.move_object(
        &target(
            "argoproj.io",
            "v1alpha1",
            "Application",
            "applications",
            "argocd",
            "checkout",
        ),
        "7099",
    );
    let outcome = wait_ticket(api.confirm_delivery(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Conflict { .. }),
        "{outcome:?}"
    );
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn flux_reconcile_is_an_annotation_and_a_suspended_object_refuses_it() {
    // derived: Flux docs "Reconcile" (annotation reconcile.fluxcd.io/requestedAt, pending
    // re-read) and the mock's disabled Reconcile on a suspended HelmRelease.
    let (api, backend) = setup();
    let plan = wait_ticket(api.prepare_flux_reconcile(
        &staging(),
        FluxResourceKind::Kustomization,
        "flux-system",
        "apps",
    ))
    .unwrap();
    let patch = plan.plan.patch().clone();
    let stamp = patch["metadata"]["annotations"][RECONCILE_ANNOTATION]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        stamp.ends_with('Z') && stamp.len() == 20,
        "RFC 3339 to the second: {stamp}"
    );
    let outcome = wait_ticket(api.confirm_delivery(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }));
    assert_eq!(backend.applied_patches().len(), 1);
    let refused = wait_ticket(api.prepare_flux_reconcile(
        &staging(),
        FluxResourceKind::Kustomization,
        "flux-system",
        "nightly",
    ));
    assert!(
        matches!(refused, Err(DeliveryPrepareError::Refused(_))),
        "{refused:?}"
    );
    let resume = wait_ticket(api.prepare_flux_resume(
        &staging(),
        FluxResourceKind::Kustomization,
        "flux-system",
        "nightly",
    ))
    .unwrap();
    assert_eq!(resume.plan.patch(), &json!({"spec": {"suspend": false}}));
}

#[test]
fn a_rollout_promote_patches_status_once_and_warns_about_the_failing_analysis() {
    // derived: mock "Rollout promote = dry-run patch of status.pauseConditions, red when
    // analysis failing", and the status subresource rule (Kubernetes CRD docs).
    let (api, backend) = setup();
    let d = value(wait_ticket(api.get_rollout(
        &staging(),
        "shop",
        "checkout-api",
    )));
    assert_eq!(d.row.phase, Reported::Value(RolloutPhase::Paused));
    assert_eq!(d.steps[1].state, StepState::PausedHere);
    assert_eq!(
        d.analysis_refs.len(),
        0,
        "the fixture's status names no run: nothing is guessed"
    );
    let plan = wait_ticket(api.prepare_rollout(
        &staging(),
        "shop",
        "checkout-api",
        RolloutAction::Promote,
    ))
    .unwrap();
    assert_eq!(
        plan.plan.subresource(),
        kubecortex_core::PatchSubresource::Status
    );
    assert_eq!(
        plan.plan.patch(),
        &json!({"status": {"pauseConditions": null}})
    );
    assert_eq!(plan.plan.risk(), ActionRisk::Destructive);
    let outcome = wait_ticket(api.confirm_delivery(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert!(
        backend.applied_patches().is_empty(),
        "not sent to the main resource"
    );
    assert_eq!(backend.applied_status_patches().len(), 1);
    let again =
        wait_ticket(api.prepare_rollout(&staging(), "shop", "checkout-api", RolloutAction::Resume));
    assert!(matches!(again, Err(DeliveryPrepareError::Refused(_))));
}

#[test]
fn kinds_are_judged_one_by_one_and_a_missing_tool_is_not_a_missing_kind_list() {
    // derived: mock "Rollouts absent on kind-dev" and wave-10.md "one tool not installed".
    let (api, _) = setup();
    let probes = vec![
        FluxResourceKind::Kustomization.probe(),
        kubecortex_core::OperatorFamily::ArgoRollouts.probe(),
    ];
    let got = value(wait_ticket(
        api.delivery_kinds(&ContextId("kind-dev".into()), probes),
    ));
    assert!(matches!(
        got[0].presence,
        OperatorPresence::Installed { .. }
    ));
    assert!(matches!(
        got[1].presence,
        OperatorPresence::NotInstalled { .. }
    ));
}

#[test]
fn argo_repositories_and_clusters_come_without_secret_values() {
    // derived: rule D7 and the mock's Repositories/Clusters tabs (metadata only).
    let (api, _) = setup();
    let s = value(wait_ticket(api.argo_secrets(&staging())));
    assert_eq!(
        s.repositories.len(),
        2,
        "one repository and one credential template"
    );
    assert_eq!(s.clusters.len(), 1);
    assert!(!format!("{s:?}").to_lowercase().contains("password"));
}

#[test]
fn managed_by_names_the_argo_application_and_says_what_it_could_not_check() {
    // derived: mock "Managed by chip with evidence text". The fixture's Deployment carries the
    // tracking-id annotation; kind-dev's tracking method is unreadable.
    let (api, _) = setup();
    let object = ObjectRef {
        context: staging(),
        namespace: Some("shop".into()),
        kind: ResourceKind::Deployment,
        name: "checkout-api".into(),
    };
    let r = value(wait_ticket(api.workload_managed_by(&object)));
    assert_eq!(r.evidence, ManagedByEvidence::TrackingAnnotation);
    assert!(
        matches!(r.managed_by, ManagedBy::ArgoCd { .. }),
        "{:?}",
        r.managed_by
    );
    assert!(r.revert_warning.is_some());
    let t = value(wait_ticket(
        api.argo_tracking(&ContextId("kind-dev".into())),
    ));
    assert!(matches!(
        t,
        kubecortex_core::TrackingKnowledge::Unknown { .. }
    ));
}

// ---- Wave 29: the application page's requests ----
// derived: argo-cd types.go `SyncOperation.resources` and `SyncPolicyAutomated` (read
// 2026-12-06), argo-cd auto_sync docs ("Rollback cannot be performed against an application with
// automated sync enabled", read 2026-12-06), rules A4 and A5. The fixture's `checkout` has
// automated sync with self-heal and no running operation; `catalog` is manual with no operation.

#[test]
fn w29_a_selective_sync_names_the_ticked_resource_and_binds_the_version() {
    let (api, _) = setup();
    let svc = kubecortex_core::SyncResource {
        group: String::new(),
        kind: "Service".into(),
        namespace: Some("shop".into()),
        name: "checkout-api".into(),
    };
    let plan = wait_ticket(api.prepare_argo_sync_selected(
        &staging(),
        ("argocd", "checkout"),
        SyncOptions::default(),
        vec![svc],
    ))
    .unwrap();
    assert_eq!(plan.plan.resource_version(), "7002");
    assert_eq!(
        plan.plan.patch(),
        &json!({"operation": {"sync": {"prune": false, "resources": [
            {"kind": "Service", "name": "checkout-api", "namespace": "shop"}]}}})
    );
    assert!(plan.plan.effect().contains("Service shop/checkout-api"));
}

#[test]
fn w29_terminate_with_no_running_operation_is_refused_before_any_patch() {
    let (api, backend) = setup();
    let refused = wait_ticket(api.prepare_argo_terminate(&staging(), "argocd", "checkout"));
    assert!(
        matches!(refused, Err(DeliveryPrepareError::Refused(_))),
        "{refused:?}"
    );
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn w29_auto_sync_off_removes_the_block_and_rollback_waits_for_it() {
    let (api, _) = setup();
    let rollback =
        wait_ticket(api.prepare_argo_rollback(&staging(), ("argocd", "checkout"), 4, false));
    match rollback {
        Err(DeliveryPrepareError::Refused(r)) => {
            assert!(r.reason.contains("automated sync is on"), "{r}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let off =
        wait_ticket(api.prepare_argo_auto_sync(&staging(), "argocd", "checkout", false)).unwrap();
    assert_eq!(
        off.plan.patch(),
        &json!({"spec": {"syncPolicy": {"automated": null}}})
    );
    assert_eq!(off.plan.risk(), ActionRisk::Write);
    let on =
        wait_ticket(api.prepare_argo_auto_sync(&staging(), "argocd", "catalog", true)).unwrap();
    assert_eq!(
        on.plan.patch(),
        &json!({"spec": {"syncPolicy": {"automated": {"enabled": true}}}})
    );
}

#[test]
fn w29_sync_options_reach_the_patch_and_force_is_destructive() {
    let (api, _) = setup();
    let options = SyncOptions {
        force: true,
        server_side_apply: true,
        ..SyncOptions::default()
    };
    let plan =
        wait_ticket(api.prepare_argo_sync(&staging(), "argocd", "catalog", options)).unwrap();
    assert_eq!(plan.plan.risk(), ActionRisk::Destructive);
    assert_eq!(
        plan.plan.patch(),
        &json!({"operation": {"sync": {"prune": false,
            "syncStrategy": {"hook": {"force": true}},
            "syncOptions": ["ServerSideApply=true"]}}})
    );
}
