//! Tests for Helm releases and the values reveal on `Api` (rules A4, A5, D4, D7). Expected
//! values are derived by hand in each test from the plan (`docs/plans/wave-6.md`) or the rule it
//! names, with the mock's data (`design/mock/index.html`, read 2026-11-29) for names, revisions
//! and texts; none is copied from the engine's output.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::{FixedClock, api_over, wait_ticket, wait_until};
use crate::fixture_backend::{HelmAvailability, HelmRun, HelmScenario, MOCK_HELM_WEBHOOK_ERROR};
use crate::{Confirmation, FixtureBackend, HelmPlan, ValuesPlan};
use kubecortex_core::{
    Clock, ContextId, DryRun, Freshness, HelmBlock, HelmConflict, HelmOp, HelmOutcome,
    NamespaceScope, PlanChanges, QueryErrorKind, QueryResult, ReleaseRef, ReleaseStatus,
};
use std::sync::Arc;
use std::time::Duration;

fn release(name: &str, namespace: &str) -> ReleaseRef {
    ReleaseRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
}

fn gateway() -> ReleaseRef {
    release("payments-gateway", "payments")
}

fn api_for(scenario: &HelmScenario) -> Api {
    api_over(Arc::new(FixtureBackend::demo_with_helm(scenario)))
}

fn rollback(api: &Api, to: i64) -> HelmPlan {
    wait_ticket(api.prepare_helm(&gateway(), HelmOp::Rollback { to })).unwrap()
}

fn row_of(api: &Api, release: &ReleaseRef) -> Option<kubecortex_core::ReleaseRow> {
    match wait_ticket(api.release_detail(release)) {
        QueryResult::Value(snapshot) => Some(snapshot.value.row),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

#[test]
fn the_chart_label_is_the_name_and_version_once() {
    // provenance: the mock's HELM list, `chart` and `app` per row (read 2026-11-29). The label is
    // chart name plus chart version ("payments-gateway-7.0.0"), never the version twice, and the
    // chart version is not the app version (edge-proxy chart 4.11.2 ships app 1.27.3).
    let api = api_for(&HelmScenario::mock());
    let context = ContextId("staging-eu".to_owned());
    let QueryResult::Value(snapshot) = wait_ticket(api.releases(&context, NamespaceScope::All))
    else {
        panic!("expected releases");
    };
    let labels: Vec<_> = snapshot
        .value
        .rows
        .iter()
        .map(|r| (r.chart_label(), r.app_version.clone()))
        .collect();
    let want = |label: &str, app: &str| (Some(label.to_owned()), Some(app.to_owned()));
    assert_eq!(
        labels,
        [
            want("edge-proxy-4.11.2", "1.27.3"),
            want("ledger-sync-1.9.0-rc2", "1.9.0-rc2"),
            want("metrics-relay-0.8.4", "0.8.4"),
            want("payments-gateway-7.0.0", "7.0.0"),
        ]
    );
}

#[test]
fn releases_are_a_snapshot_sorted_by_namespace_and_name() {
    // provenance: the mock's HELM list (four releases); order derived from plan wave-6 "Sorted
    // (namespace, name)"; freshness from rule A2 (no watch, so a snapshot at the Api clock).
    let api = api_for(&HelmScenario::mock());
    let context = ContextId("staging-eu".to_owned());
    let QueryResult::Value(snapshot) = wait_ticket(api.releases(&context, NamespaceScope::All))
    else {
        panic!("expected releases");
    };
    let names: Vec<_> = snapshot
        .value
        .rows
        .iter()
        .map(|r| (r.namespace.as_str(), r.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("ingress", "edge-proxy"),
            ("ledger-sync", "ledger-sync"),
            ("monitoring", "metrics-relay"),
            ("payments", "payments-gateway"),
        ]
    );
    assert_eq!(
        snapshot.freshness,
        Freshness::Snapshot {
            at: FixedClock.now()
        }
    );
    assert_eq!(snapshot.value.rows[3].revision, 15);
}

#[test]
fn a_forbidden_namespace_makes_the_list_partial_and_names_it() {
    // provenance: the mock's "partial" state drops the ingress release and says why (rule A1).
    let mut scenario = HelmScenario::mock();
    scenario.forbidden_namespaces = vec!["ingress".to_owned()];
    let api = api_for(&scenario);
    let context = ContextId("staging-eu".to_owned());
    let QueryResult::Value(snapshot) = wait_ticket(api.releases(&context, NamespaceScope::All))
    else {
        panic!("expected releases");
    };
    assert_eq!(snapshot.value.rows.len(), 3);
    assert_eq!(
        snapshot.scope,
        kubecortex_core::ResultScope::Partial {
            missing: vec!["ingress".to_owned()]
        }
    );
}

#[test]
fn a_rollback_plan_is_bound_to_the_revision_read_and_names_what_changes() {
    // provenance: mock HELMD payments-gateway: revision 15, previous 14, 7 objects, and a diff
    // that changes one object (the Deployment) and leaves two named objects unchanged, so
    // 7 - 1 = 6 unchanged.
    let api = api_for(&HelmScenario::mock());
    let plan = rollback(&api, 14);
    assert_eq!(plan.bound_revision(), 15);
    assert_eq!(plan.op(), HelmOp::Rollback { to: 14 });
    assert_eq!(plan.risk(), kubecortex_core::ActionRisk::Destructive);
    assert!(!plan.blocked());
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    let PlanChanges::Rollback { changed, unchanged } = plan.changes() else {
        panic!("expected rollback changes");
    };
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].kind, "Deployment");
    assert_eq!(changed[0].name, "payments-gateway");
    assert_eq!(*unchanged, 6);
}

#[test]
fn a_confirmed_rollback_creates_the_next_revision_and_is_verified_by_a_re_read() {
    // provenance: mock helmView "rolled": revision 16 created from 14, described "Rollback to
    // 14", deployed; revision 15 becomes superseded.
    let api = api_for(&HelmScenario::mock());
    let plan = rollback(&api, 14);
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    let HelmOutcome::Done { new_revision, .. } = outcome else {
        panic!("expected done, got {outcome:?}");
    };
    assert_eq!(new_revision, Some(16));
    let QueryResult::Value(snapshot) = wait_ticket(api.release_detail(&gateway())) else {
        panic!("expected a detail");
    };
    assert_eq!(snapshot.value.row.revision, 16);
    assert_eq!(snapshot.value.row.status, ReleaseStatus::Deployed);
    assert_eq!(
        snapshot.value.history[0].description.as_deref(),
        Some("Rollback to 14")
    );
    assert_eq!(
        snapshot.value.history[1].status,
        Some(ReleaseStatus::Superseded)
    );
}

#[test]
fn a_rollback_clears_the_pods_failing_count() {
    // provenance: the mock's payments-gateway has `bad:true` until `S.hdone` is set by a
    // rollback, and the badge is gone afterwards (helmView: `bad: r.bad && !S.hdone[name]`).
    // Before: 2 of its 3 pods are not ready (the Topology fixture's 1 of 3 ready).
    let api = api_for(&HelmScenario::mock());
    let before = row_of(&api, &gateway()).expect("a row");
    assert_eq!(before.pods_failing, Some(2));
    let other = row_of(&api, &release("edge-proxy", "ingress")).expect("a row");
    assert_eq!(other.pods_failing, Some(0));
    let plan = rollback(&api, 14);
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    assert!(matches!(outcome, HelmOutcome::Done { .. }), "{outcome:?}");
    let after = row_of(&api, &gateway()).expect("a row");
    assert_eq!(after.pods_failing, Some(0));
}

#[test]
fn a_release_that_moved_after_the_dialog_is_a_conflict_and_helm_does_not_run() {
    // provenance: rule A5 and the mock's "moved" state: confirmed at 15, the cluster is at 16, so
    // nothing runs and the newer revision is never rolled back.
    let mut scenario = HelmScenario::mock();
    scenario.move_on_prepare = true;
    let api = api_for(&scenario);
    let plan = rollback(&api, 14);
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    assert_eq!(
        outcome,
        HelmOutcome::Conflict(HelmConflict { bound: 15, now: 16 })
    );
    let row = row_of(&api, &gateway()).unwrap();
    assert_eq!(
        row.revision, 16,
        "nothing was created on top of revision 16"
    );
    let QueryResult::Value(snapshot) = wait_ticket(api.release_detail(&gateway())) else {
        panic!("expected a detail");
    };
    assert_eq!(
        snapshot.value.history[0].description.as_deref(),
        Some("Upgrade complete"),
        "the newest revision is still the one another party made"
    );
}

#[test]
fn a_pending_release_cannot_be_prepared() {
    // provenance: plan wave-6 "Pending releases": Helm does not start an operation on a pending
    // release; the reason is Unsupported with the status named (rule A1). Mock: ledger-sync.
    let api = api_for(&HelmScenario::mock());
    let error = wait_ticket(api.prepare_helm(
        &release("ledger-sync", "ledger-sync"),
        HelmOp::Rollback { to: 2 },
    ))
    .unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
    assert!(
        error.message.contains("pending-upgrade"),
        "{}",
        error.message
    );
}

#[test]
fn without_helm_nothing_can_be_prepared_and_the_block_says_so() {
    // provenance: mock "nohelm" state: Rolling back and uninstalling run the helm program.
    let api = api_for(&HelmScenario::mock());
    let backend = FixtureBackend::demo_with_helm(&HelmScenario::mock());
    backend.set_helm_availability(HelmAvailability::Missing("install Helm 3 or 4".to_owned()));
    let api_missing = api_over(Arc::new(backend));
    let context = ContextId("staging-eu".to_owned());
    let block = wait_ticket(api_missing.helm_block(&context, Some(&gateway())));
    assert!(matches!(block, Some(HelmBlock::NoHelm { .. })), "{block:?}");
    let error = wait_ticket(api_missing.prepare_helm(&gateway(), HelmOp::Uninstall)).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
    assert_eq!(
        wait_ticket(api.helm_block(&context, Some(&gateway()))),
        None
    );
}

#[test]
fn a_rollback_to_a_revision_that_is_not_stored_is_refused_before_any_dry_run() {
    // provenance: mock History: only stored revisions can be rolled back to; 99 is not one.
    let api = api_for(&HelmScenario::mock());
    let error = wait_ticket(api.prepare_helm(&gateway(), HelmOp::Rollback { to: 99 })).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
}

#[test]
fn an_unreadable_revision_cannot_be_rolled_back_to() {
    // provenance: mock "unreadable": revision 12 did not decode and its Roll back button is off.
    let api = api_for(&HelmScenario::mock().with_unreadable());
    let error = wait_ticket(api.prepare_helm(&gateway(), HelmOp::Rollback { to: 12 })).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
}

#[test]
fn a_refused_dry_run_blocks_the_plan_and_the_run_is_cancelled() {
    // provenance: rule A4: no dry run accepted, no confirm; the release is untouched.
    let mut scenario = HelmScenario::mock();
    scenario.run = HelmRun::DryRunRefused("the chart no longer renders".to_owned());
    let api = api_for(&scenario);
    let plan = rollback(&api, 14);
    assert!(plan.blocked());
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    assert!(
        matches!(outcome, HelmOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(row_of(&api, &gateway()).unwrap().revision, 15);
}

#[test]
fn a_helm_failure_reads_the_release_again_and_never_logs_helms_text() {
    // provenance: mock "failed": the release is at revision 16 with status failed and Helm said
    // the webhook text; rule D7: Debug never prints it.
    let mut scenario = HelmScenario::mock();
    scenario.run = HelmRun::Fail(MOCK_HELM_WEBHOOK_ERROR.to_owned());
    let api = api_for(&scenario);
    let plan = rollback(&api, 14);
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    let debug = format!("{outcome:?}");
    let HelmOutcome::Failed { error, release_now } = outcome else {
        panic!("expected failed, got {debug}");
    };
    assert!(error.message.contains("images.policy.example.com"));
    let now = release_now.expect("the release is read again");
    assert_eq!((now.revision, now.status), (16, ReleaseStatus::Failed));
    assert!(!debug.contains("images.policy.example.com"), "{debug}");
}

#[test]
fn a_protected_context_needs_the_release_name_typed() {
    // provenance: rule A4: on a protected context the typed name must equal the target's name,
    // here the release name.
    let api = api_for(&HelmScenario::mock());
    api.set_protected(&ContextId("staging-eu".to_owned()), true)
        .unwrap();
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a plan needing the release name, a wrong name cancelled and
    // "payments-gateway" rolling back; now a Helm rollback on production is refused at
    // prepare, so the release stays at revision 15.
    let error = wait_ticket(api.prepare_helm(&gateway(), HelmOp::Rollback { to: 14 })).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(row_of(&api, &gateway()).unwrap().revision, 15);
}

#[test]
fn a_context_switch_cancels_a_prepared_plan() {
    // provenance: rule A5: cancel_pending bumps the epoch the plan carries.
    let api = api_for(&HelmScenario::mock());
    let plan = rollback(&api, 14);
    api.cancel_pending(&ContextId("staging-eu".to_owned()));
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    assert!(
        matches!(outcome, HelmOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(row_of(&api, &gateway()).unwrap().revision, 15);
}

#[test]
fn an_uninstall_removes_the_release_and_is_verified_by_a_re_read() {
    // provenance: mock helmRun "gone": the release is gone from Helm storage afterwards; the
    // plan counts the 4 stored revisions of payments-gateway (mock history) and 7 objects.
    let api = api_for(&HelmScenario::mock());
    let plan = wait_ticket(api.prepare_helm(&gateway(), HelmOp::Uninstall)).unwrap();
    let PlanChanges::Uninstall {
        objects,
        kept,
        revisions,
    } = plan.changes()
    else {
        panic!("expected uninstall changes");
    };
    assert_eq!((objects.len(), kept.len(), *revisions), (7, 0, 4));
    let outcome = wait_ticket(api.run_helm_op(plan, Confirmation::default()));
    assert!(
        matches!(
            outcome,
            HelmOutcome::Done {
                new_revision: None,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(row_of(&api, &gateway()), None);
}

#[test]
fn a_run_keeps_going_when_its_ticket_is_dropped() {
    // provenance: plan wave-6 (rule D4 deviation): a Helm run is not cancelled by dropping the
    // ticket, because killing Helm mid-operation can leave the release pending.
    let api = api_for(&HelmScenario::mock());
    let plan = rollback(&api, 14);
    drop(api.run_helm_op(plan, Confirmation::default()));
    wait_until(|| row_of(&api, &gateway()).is_some_and(|row| row.revision == 16));
}

#[test]
fn the_plan_debug_prints_no_helm_text() {
    // provenance: rule D7: a plan prints release, op and counts only.
    let api = api_for(&HelmScenario::mock());
    let plan = rollback(&api, 14);
    let debug = format!("{plan:?}");
    assert!(!debug.contains("Helm accepts"), "{debug}");
    assert!(debug.contains("payments-gateway"), "{debug}");
}

fn values_plan(api: &Api, revision: i64) -> ValuesPlan {
    wait_ticket(api.prepare_reveal_values(&gateway(), revision)).unwrap()
}

#[test]
fn values_reveal_for_sixty_seconds_and_the_value_never_prints() {
    // provenance: mock helmValues: shown for 60 seconds; rule D7: no Debug of a value. The
    // expected text is the mock's fictional `replicaCount: 3` line.
    let api = api_for(&HelmScenario::mock());
    let plan = values_plan(&api, 15);
    assert!(plan.permission_allowed());
    let revealed = wait_ticket(api.reveal_values(plan, Confirmation::default())).unwrap();
    let text = String::from_utf8(revealed.value().expose().to_vec()).unwrap();
    assert!(text.starts_with("replicaCount: 3\n"), "{text}");
    assert_eq!(revealed.revision(), 15);
    assert_eq!(
        revealed.expires_at(),
        FixedClock.now() + Duration::from_secs(60)
    );
    let debug = format!("{revealed:?}");
    assert!(!debug.contains("fictional-pw"), "{debug}");
}

#[test]
fn a_denied_values_permission_refuses_and_reads_nothing() {
    // provenance: rule A4: a denied permission check stops the reveal; the reason is the
    // server's words.
    let mut scenario = HelmScenario::mock();
    scenario.values_denied = Some("get secrets is forbidden in payments".to_owned());
    let api = api_for(&scenario);
    let plan = values_plan(&api, 15);
    assert!(!plan.permission_allowed());
    let error = wait_ticket(api.reveal_values(plan, Confirmation::default())).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Refused);
}

#[test]
fn a_changed_epoch_refuses_a_values_reveal() {
    // provenance: rule A5.
    let api = api_for(&HelmScenario::mock());
    let plan = values_plan(&api, 15);
    api.cancel_pending(&ContextId("staging-eu".to_owned()));
    let error = wait_ticket(api.reveal_values(plan, Confirmation::default())).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Refused);
}

#[test]
fn an_unreadable_revision_has_no_values_to_reveal() {
    // provenance: mock "unreadable": revision 12 did not decode.
    let api = api_for(&HelmScenario::mock().with_unreadable());
    let plan = values_plan(&api, 12);
    let error = wait_ticket(api.reveal_values(plan, Confirmation::default())).unwrap_err();
    assert_eq!(error.kind, QueryErrorKind::Conflict);
}

#[test]
fn the_topology_watch_delivers_the_scripted_inputs() {
    // provenance: the mock's TOPO data: 3 Services, 3 workloads, 1 Ingress.
    let api = api_for(&HelmScenario::mock());
    let context = ContextId("staging-eu".to_owned());
    let watch = api.watch_topology(&context, NamespaceScope::All);
    wait_until(|| watch.latest().is_some());
    let latest = watch.latest().unwrap();
    let QueryResult::Value(snapshot) = &*latest else {
        panic!("expected inputs");
    };
    let inputs = &snapshot.value[0];
    assert_eq!(
        (
            inputs.ingresses.len(),
            inputs.services.len(),
            inputs.workloads.len()
        ),
        (1, 3, 3)
    );
}
