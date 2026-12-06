//! Wave 10 step 0 through `Api` over the fixture backend: operator presence, the generic watch,
//! the closed status parsers on what it delivers, and the generic gated merge patch (rules A1,
//! A3, A4, A5). The fixture's cluster behaviour is invented; every expectation below carries its
//! own derivation. The controllers' effects are `pending` (decision P3).
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket, wait_until};
use super::{Api, Watch};
use crate::{Confirmation, FixtureBackend, MergePatchRequest, crd_kind};
use kubecortex_core::{
    ActionOutcome, ActionRisk, ArgoHealth, ArgoSync, ContextId, CustomObject, DryRun, FluxReady,
    GatedPatchTarget, NamespaceScope, OperatorFamily, OperatorPresence, QueryErrorKind,
    QueryResult, RolloutPhase,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn setup() -> (Api, Arc<FixtureBackend>) {
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    (api_over(backend.clone()), backend)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn presence_of(api: &Api, context: &str) -> Vec<(OperatorFamily, OperatorPresence)> {
    let result = wait_ticket(api.operator_presence(&ctx(context)));
    let QueryResult::Value(s) = result else {
        panic!("expected presence: {result:?}");
    };
    s.value
        .into_iter()
        .map(|o| (o.family, o.presence))
        .collect()
}

#[test]
fn presence_states_for_every_mock_state() {
    // derived: wave-10.md "Mock first (M10)": Delivery home with all three tools; with one tool
    // not installed; with list forbidden. "Done when": the four closed presence states.
    let (api, _) = setup();
    let ok = |family: OperatorFamily| OperatorPresence::Installed {
        served_versions: family
            .known_versions()
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
    };
    assert_eq!(
        presence_of(&api, "staging-eu"),
        vec![
            (OperatorFamily::ArgoCd, ok(OperatorFamily::ArgoCd)),
            (OperatorFamily::Flux, ok(OperatorFamily::Flux)),
            (
                OperatorFamily::ArgoRollouts,
                ok(OperatorFamily::ArgoRollouts)
            ),
            (
                OperatorFamily::ExternalSecrets,
                ok(OperatorFamily::ExternalSecrets)
            ),
        ]
    );
    let kind_dev = presence_of(&api, "kind-dev");
    assert_eq!(
        kind_dev[2],
        (
            OperatorFamily::ArgoRollouts,
            OperatorPresence::NotInstalled {
                crd: "rollouts.argoproj.io".into()
            }
        )
    );
    let prod = presence_of(&api, "prod-payments");
    assert!(matches!(prod[0].1, OperatorPresence::NotReadable { .. }));
    assert_eq!(
        prod[2].1,
        OperatorPresence::UnsupportedVersion {
            served: vec!["v2".into()],
            known: vec!["v1alpha1".into()]
        }
    );
}

#[test]
fn a_context_without_a_presence_script_is_unsupported_not_empty() {
    // derived: rule A1: never an empty list for "unknown".
    let (api, _) = setup();
    let result = wait_ticket(api.operator_presence(&ctx("edge-lab")));
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}

fn watch_all(api: &Api, family: OperatorFamily) -> Watch<CustomObject> {
    api.watch_objects(&ctx("staging-eu"), crd_kind(family), NamespaceScope::All)
}

fn rows(watch: &Watch<CustomObject>) -> Vec<CustomObject> {
    wait_until(|| watch.latest().is_some());
    let latest = watch.latest().unwrap();
    let QueryResult::Value(s) = latest.as_ref() else {
        panic!("expected rows: {latest:?}");
    };
    assert!(s.freshness.is_live(), "the watch is connected");
    s.value.clone()
}

fn str_at<'a>(o: &'a CustomObject, field: &str, path: &[&str]) -> Option<&'a str> {
    let mut v = o.fields.get(field)?;
    for key in path {
        v = v.get(*key)?;
    }
    v.as_str()
}

#[test]
fn argo_apps_cover_every_health_and_sync_value_and_one_unknown_string() {
    // derived: wave-10.md "Mock first (M10)": "Argo CD app list (each health and sync value,
    // unknown value)"; the closed values are in kubecortex_core::operators::status (upstream
    // references read 2026-11-30). "Hibernating" is not an Argo CD health value.
    let (api, _) = setup();
    let watch = watch_all(&api, OperatorFamily::ArgoCd);
    let apps = rows(&watch);
    let mut healths = Vec::new();
    let mut syncs = Vec::new();
    let mut unknown = Vec::new();
    for app in &apps {
        let health = str_at(app, "status", &["health", "status"]).unwrap();
        match ArgoHealth::parse(health) {
            Ok(h) => healths.push(h),
            Err(e) => unknown.push(e.reason()),
        }
        syncs.push(ArgoSync::parse(str_at(app, "status", &["sync", "status"]).unwrap()).unwrap());
    }
    healths.sort();
    syncs.sort();
    syncs.dedup();
    assert_eq!(
        healths,
        vec![
            ArgoHealth::Healthy,
            ArgoHealth::Progressing,
            ArgoHealth::Degraded,
            ArgoHealth::Suspended,
            ArgoHealth::Missing,
            ArgoHealth::Unknown
        ]
    );
    assert_eq!(
        syncs,
        vec![ArgoSync::Synced, ArgoSync::OutOfSync, ArgoSync::Unknown]
    );
    assert_eq!(
        unknown,
        vec!["unknown argo cd health 'Hibernating'".to_owned()]
    );
}

#[test]
fn flux_list_has_failing_suspended_absent_and_reconciling() {
    // derived: wave-10.md "Flux list with suspended and failing"; Flux Ready states from the
    // Kustomization docs (fluxcd.io, read 2026-11-30): False/BuildFailed, Unknown while
    // reconciling, no condition before the first reconcile; `spec.suspend` is the suspend flag.
    let (api, _) = setup();
    let watch = watch_all(&api, OperatorFamily::Flux);
    let list = rows(&watch);
    let ready = |o: &CustomObject| {
        let cond = o
            .fields
            .get("status")
            .and_then(|s| s.get("conditions"))
            .and_then(|c| c.as_array())
            .and_then(|c| c.iter().find(|c| c["type"] == "Ready"))
            .map(|c| (c["status"].as_str().unwrap(), c["reason"].as_str()));
        FluxReady::parse(cond).unwrap()
    };
    let by = |n: &str| list.iter().find(|o| o.name == n).unwrap();
    assert!(
        matches!(ready(by("infra")), FluxReady::False { reason: Some(r) } if r == "BuildFailed")
    );
    assert_eq!(ready(by("fresh")), FluxReady::Absent);
    assert!(matches!(ready(by("syncing")), FluxReady::Unknown { .. }));
    assert_eq!(by("nightly").fields["spec"]["suspend"], json!(true));
}

#[test]
fn a_rollout_is_paused_at_a_step_with_a_failing_analysis() {
    // derived: wave-10.md "Rollout details paused at a step with an analysis failing"; the
    // phase strings are argo-rollouts RolloutPhase (read 2026-11-30); the step index is
    // `status.currentStepIndex` against `spec.strategy.canary.steps` (wave-10.md task 10c).
    let (api, _) = setup();
    let rollouts = rows(&watch_all(&api, OperatorFamily::ArgoRollouts));
    let rollout = &rollouts[0];
    assert_eq!(
        RolloutPhase::parse(str_at(rollout, "status", &["phase"]).unwrap()),
        Ok(RolloutPhase::Paused)
    );
    assert_eq!(rollout.fields["status"]["currentStepIndex"], json!(1));
    assert_eq!(
        rollout.fields["spec"]["strategy"]["canary"]["steps"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
}

#[test]
fn the_namespace_scope_filters_the_objects() {
    // derived: NamespaceScope::One keeps one namespace's rows (as the other fixture watches).
    let (api, _) = setup();
    let watch = api.watch_objects(
        &ctx("staging-eu"),
        crd_kind(OperatorFamily::ArgoCd),
        NamespaceScope::One("elsewhere".into()),
    );
    assert_eq!(rows(&watch).len(), 0);
}

fn target(context: &str, name: &str) -> GatedPatchTarget {
    GatedPatchTarget {
        context: ctx(context),
        group: "argoproj.io".into(),
        version: "v1alpha1".into(),
        kind: "Application".into(),
        plural: "applications".into(),
        namespace: Some("argocd".into()),
        name: name.into(),
    }
}

fn request(t: GatedPatchTarget, rv: &str) -> MergePatchRequest {
    MergePatchRequest {
        target: t,
        resource_version: rv.into(),
        patch: json!({"metadata": {"annotations": {"argocd.argoproj.io/refresh": "normal"}}}),
        verb: "Refresh".into(),
        risk: ActionRisk::Write,
        effect: "Asks Argo CD to refresh application checkout.".into(),
        controller_dependent: true,
    }
}

#[test]
fn a_confirmed_patch_is_bound_to_the_shown_version_and_names_the_controller_caveat() {
    // derived: rules A4 and A5 and wave-10.md "Done when": a dry run shown first, the patch bound
    // to the version shown, and controller-dependent actions say the effect is not verified.
    let (api, backend) = setup();
    let plan =
        wait_ticket(api.prepare_merge_patch(request(target("staging-eu", "checkout"), "7002")))
            .unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.resource_version(), "7002");
    assert!(
        plan.effect()
            .contains("depends on the controller and is not verified")
    );
    assert_eq!(plan.risk(), ActionRisk::Write);
    assert!(
        backend.applied_patches().is_empty(),
        "prepare changes nothing"
    );
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let applied = backend.applied_patches();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].resource_version, "7002");
    assert_eq!(applied[0].target.name, "checkout");
}

#[test]
fn a_patch_stale_at_confirm_is_a_conflict_and_is_never_retried() {
    // derived: rule A5: "A conflict (the object changed since it was shown) is reported, never
    // retried silently with the newer version." The object moves to 7099 after the dry run.
    let (api, backend) = setup();
    let t = target("staging-eu", "checkout");
    let plan = wait_ticket(api.prepare_merge_patch(request(t.clone(), "7002"))).unwrap();
    backend.move_object(&t, "7099");
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    let ActionOutcome::Conflict {
        confirmed_version, ..
    } = outcome
    else {
        panic!("expected a conflict: {outcome:?}");
    };
    assert_eq!(confirmed_version, "7002");
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn a_patch_stale_at_prepare_is_rejected_by_the_dry_run_and_refused_by_the_gate() {
    // derived: rule A4: a dry run the server rejects (here a 409 for a stale version) stops the
    // action before the real call.
    let (api, backend) = setup();
    let plan = wait_ticket(api.prepare_merge_patch(request(target("staging-eu", "checkout"), "1")))
        .unwrap();
    assert!(
        matches!(plan.dry_run(), DryRun::Rejected(e) if e.kind == QueryErrorKind::Conflict),
        "{:?}",
        plan.dry_run()
    );
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn a_second_patch_with_the_old_version_conflicts_after_the_first_lands() {
    // derived: Kubernetes API concepts "Resource versions": every write moves the version, so
    // the same bound version cannot be used twice.
    let (api, _) = setup();
    let t = target("staging-eu", "catalog");
    for expect_done in [true, false] {
        let plan = wait_ticket(api.prepare_merge_patch(request(t.clone(), "7001"))).unwrap();
        let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
        let is_done = matches!(outcome, ActionOutcome::Done { .. });
        let cancelled = matches!(outcome, ActionOutcome::Cancelled { .. });
        // The second prepare sees the moved object, so its dry run is rejected and the gate
        // cancels; nothing reaches the cluster either way.
        assert_eq!(is_done, expect_done, "{outcome:?}");
        assert_eq!(cancelled, !expect_done, "{outcome:?}");
    }
}

#[test]
fn a_protected_context_needs_the_typed_name_and_a_switch_cancels_the_plan() {
    // derived: rules A4 (typed name on protected contexts) and A5 (switching cancels pending
    // confirmations), as for every other action.
    let (api, backend) = setup();
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    let t = target("staging-eu", "checkout");
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: on the protected context a plan needing the typed name, then
    // a switch cancelling it and a typed confirm patching; now a generic merge patch on
    // production is refused at prepare. The switch and the confirm are kept off production.
    let error = wait_ticket(api.prepare_merge_patch(request(t.clone(), "7002"))).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(backend.applied_patches().len(), 0);
    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `set_protected(.., false)` cleared the flag; now that is refused,
    // so the flag is cleared through `turn_off_production` with the name typed.
    api.turn_off_production(&ctx("staging-eu"), "staging-eu")
        .unwrap();
    let plan = wait_ticket(api.prepare_merge_patch(request(t.clone(), "7002"))).unwrap();
    api.cancel_pending(&ctx("staging-eu"));
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Cancelled { .. }));
    let plan = wait_ticket(api.prepare_merge_patch(request(t, "7002"))).unwrap();
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(backend.applied_patches().len(), 1);
}

#[test]
fn an_empty_version_is_refused_before_any_call() {
    // derived: rule A5: a patch without a version would be unconditional.
    let (api, _) = setup();
    let result =
        wait_ticket(api.prepare_merge_patch(request(target("staging-eu", "checkout"), "")));
    assert!(result.is_err());
}
