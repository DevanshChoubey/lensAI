//! Wave 40 workload actions through `Api`, over the fixture backend: every one passes the one
//! gate, nothing is sent before it, and a production context gets no direct write.
//!
//! Provenance: derived from rules A4, A5, A10 and A11 in docs/engineering-rules.md, the Wave 40
//! area 4 section of docs/plans/2026-12-12-wave-40-gaps.md (Decisions 1 and 4) and
//! design/mock/NOTES.md. Objects are fictional.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::{
    ActionBehavior, Api, ChangeKind, Confirmation, FixtureBackend, OpPlan, ProductionDraft,
    ProductionVerdict,
};
use kubecortex_core::{
    ActionOutcome, ContextId, DryRun, GatedPatchTarget, ImageChange, McpChange, ObjectRef,
    QueryErrorKind, ResourceKind, WorkloadAction,
};
use std::sync::Arc;

fn api(backend: FixtureBackend) -> (Api, Arc<FixtureBackend>) {
    let backend = Arc::new(backend);
    (api_over(backend.clone()), backend)
}

fn demo() -> (Api, Arc<FixtureBackend>) {
    api(FixtureBackend::demo_with(|_| {}))
}

fn object(kind: ResourceKind, ns: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some(ns.into()),
        kind,
        name: name.into(),
    }
}

fn cron() -> GatedPatchTarget {
    object(ResourceKind::CronJob, "ledger-sync", "ledger-export").patch_target()
}

fn checkout() -> GatedPatchTarget {
    object(ResourceKind::Deployment, "checkout", "checkout-api").patch_target()
}

fn set_api(to: &str) -> WorkloadAction {
    WorkloadAction::SetImage {
        changes: vec![ImageChange {
            container: "api".into(),
            from: "registry.example.com/checkout-api:4.12.0".into(),
            to: to.into(),
        }],
    }
}

fn confirm(api: &Api, plan: OpPlan) -> ActionOutcome {
    wait_ticket(api.confirm_op(plan, Confirmation::default()))
}

#[test]
fn trigger_names_the_job_from_the_clock_and_creates_it_once_confirmed() {
    // derived: Decisions 4: `<cronjob>-manual-HHMM`. The test clock reads 500000 hours after the
    // Unix epoch; 500000 = 24 * 20833 + 8, so the time of day in UTC is 08:00 and the name is
    // ledger-export-manual-0800.
    let (api, backend) = demo();
    let plan = wait_ticket(api.prepare_trigger_cronjob(cron())).unwrap();
    assert!(plan.effect().starts_with(
        "Creates Job ledger-sync/ledger-export-manual-0800 from spec.jobTemplate of CronJob ledger-export"
    ));
    assert_eq!(plan.verb(), "Trigger now");
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(
        backend.workload_actions(),
        Vec::new(),
        "preparing changes nothing"
    );
    let rows = &plan.view().unwrap().rows;
    assert_eq!(rows[0].1, "Job ledger-sync/ledger-export-manual-0800");
    assert!(matches!(confirm(&api, plan), ActionOutcome::Done { .. }));
    assert_eq!(
        backend.workload_actions(),
        [(
            WorkloadAction::TriggerCronJob {
                job_name: "ledger-export-manual-0800".into()
            },
            cron()
        )]
    );
}

#[test]
fn suspend_and_resume_say_who_owns_the_cronjob() {
    // derived: the mock's Suspend (owned by Helm) and Resume (owned by Flux) confirmations.
    let (api, backend) = demo();
    let suspend =
        wait_ticket(api.prepare_workload_action(WorkloadAction::SuspendCronJob, cron())).unwrap();
    assert!(
        suspend
            .effect()
            .starts_with("Sets spec.suspend to true on CronJob ledger-sync/ledger-export.")
    );
    assert!(suspend.notes()[0].contains("Installed by Helm release ledger-sync"));
    let flux = object(ResourceKind::CronJob, "checkout", "cart-cleanup").patch_target();
    let resume =
        wait_ticket(api.prepare_workload_action(WorkloadAction::ResumeCronJob, flux)).unwrap();
    assert!(resume.notes()[0].contains("Managed by Flux Kustomization checkout"));
    assert!(matches!(confirm(&api, suspend), ActionOutcome::Done { .. }));
    assert_eq!(backend.workload_actions().len(), 1);
}

#[test]
fn set_image_shows_the_table_and_the_rollout_before_anything_is_sent() {
    let (api, backend) = demo();
    let plan = wait_ticket(api.prepare_workload_action(
        set_api("registry.example.com/checkout-api:4.12.1"),
        checkout(),
    ))
    .unwrap();
    let view = plan.view().unwrap();
    assert_eq!(view.images.len(), 2, "every container is listed");
    assert_eq!(view.images[1].new, None, "the sidecar stays as it is");
    assert!(view.rollout.as_deref().unwrap().contains("revision 13"));
    assert_eq!(backend.workload_actions(), Vec::new());
    assert!(matches!(confirm(&api, plan), ActionOutcome::Done { .. }));
}

#[test]
fn a_refused_dry_run_blocks_the_confirmation_and_changes_nothing() {
    // derived: rule A4 and the mock's "W40 Workload action dry run: refused": the dry run's
    // refusal is shown and the change cannot be confirmed.
    let refusal = "jobs.batch is forbidden: exceeded quota";
    let (api, backend) = self::api(FixtureBackend::demo_with(|s| {
        s.actions = ActionBehavior::Reject(QueryErrorKind::Forbidden, refusal.into());
    }));
    let plan = wait_ticket(api.prepare_trigger_cronjob(cron())).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Rejected(e) if e.message.contains(refusal)));
    let ActionOutcome::Cancelled { reason } = confirm(&api, plan) else {
        panic!("a refused dry run must not run");
    };
    assert!(reason.contains(refusal));
    assert_eq!(backend.workload_actions(), Vec::new());
}

#[test]
fn a_plan_over_a_moved_object_is_a_conflict() {
    let (api, backend) = self::api(FixtureBackend::demo_with(|s| {
        s.actions = ActionBehavior::Conflict;
    }));
    let plan =
        wait_ticket(api.prepare_workload_action(WorkloadAction::SuspendCronJob, cron())).unwrap();
    assert!(matches!(
        confirm(&api, plan),
        ActionOutcome::Conflict { .. }
    ));
    assert_eq!(backend.workload_actions(), Vec::new());
}

#[test]
fn what_is_not_offered_for_the_kind_is_refused_before_any_call() {
    let (api, _) = demo();
    for (action, target) in [
        (WorkloadAction::SuspendCronJob, checkout()),
        (set_api("registry.example.com/x:1"), cron()),
        (
            WorkloadAction::TriggerCronJob {
                job_name: "BAD".into(),
            },
            cron(),
        ),
    ] {
        assert!(
            wait_ticket(api.prepare_workload_action(action.clone(), target)).is_err(),
            "{action:?}"
        );
    }
}

#[test]
fn a_cronjob_name_too_long_for_a_job_name_cannot_be_triggered() {
    // derived: 52 + len("-manual-HHMM") = 64 > 63, see core's manual_job_name test.
    let (api, _) = demo();
    let long = object(ResourceKind::CronJob, "ledger-sync", &"a".repeat(52)).patch_target();
    let error = wait_ticket(api.prepare_trigger_cronjob(long)).unwrap_err();
    assert!(error.message.contains("64 characters"), "{}", error.message);
}

#[test]
fn production_gets_no_trigger_and_a_pull_request_for_the_rest() {
    // derived: Decisions 1 of the wave plan: Trigger now is not offered on a protected context;
    // Suspend, Resume and Set image are pull request drafts, never a direct write (A11).
    let (api, backend) = demo();
    let context = ContextId("staging-eu".into());
    let early =
        wait_ticket(api.prepare_workload_action(WorkloadAction::SuspendCronJob, cron())).unwrap();
    api.set_protected(&context, true).unwrap();
    assert!(
        matches!(confirm(&api, early), ActionOutcome::Cancelled { .. }),
        "a plan from before"
    );
    assert!(matches!(
        api.production_gate(&context, ChangeKind::CronJobTrigger),
        ProductionVerdict::Unsupported { .. }
    ));
    for kind in [
        ChangeKind::CronJobSuspend,
        ChangeKind::CronJobResume,
        ChangeKind::SetImage,
    ] {
        assert_eq!(
            api.production_gate(&context, kind),
            ProductionVerdict::PullRequest,
            "{kind:?}"
        );
    }
    for error in [
        wait_ticket(api.prepare_trigger_cronjob(cron())).unwrap_err(),
        wait_ticket(api.prepare_workload_action(WorkloadAction::SuspendCronJob, cron()))
            .unwrap_err(),
        wait_ticket(api.prepare_workload_action(WorkloadAction::ResumeCronJob, cron()))
            .unwrap_err(),
        wait_ticket(api.prepare_workload_action(set_api("registry.example.com/x:1"), checkout()))
            .unwrap_err(),
    ] {
        assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
        assert!(error.message.contains("A11"), "{error:?}");
    }
    assert_eq!(backend.workload_actions(), Vec::new());
}

#[test]
fn the_pull_request_drafts_are_for_a_known_source_only() {
    // derived: rule A11: a draft goes against the object's Git source, or is Unsupported with
    // the reason. The demo fixture's CronJob has no Argo CD or Flux owner and no linked
    // repository, so the answer is Unsupported naming A11 and "No Git source".
    let (api, _) = demo();
    api.set_protected(&ContextId("staging-eu".into()), true)
        .unwrap();
    let change = McpChange::SuspendCronJob {
        target: object(ResourceKind::CronJob, "ledger-sync", "ledger-export"),
        suspend: true,
    };
    assert_eq!(change.title(), "Suspend CronJob ledger-export");
    let draft =
        wait_ticket(api.draft_pull_request(change, "suspend while the export is fixed".into()));
    let ProductionDraft::Unsupported { reason } = draft else {
        panic!("no source is known");
    };
    assert!(reason.contains("No Git source"), "{reason}");
    // The drafts of the three kinds are drafts, not "not offered".
    let image = McpChange::SetImage {
        target: object(ResourceKind::Deployment, "checkout", "checkout-api"),
        changes: vec![],
    };
    let ProductionDraft::Unsupported { reason } =
        wait_ticket(api.draft_pull_request(image, String::new()))
    else {
        panic!("no source is known");
    };
    assert!(!reason.contains("is not offered"), "{reason}");
}

#[test]
fn workload_now_reads_what_the_pane_and_the_form_need() {
    // derived: the CronJob pane picks Suspend or Resume from spec.suspend, and the Set image form
    // lists each container with its current image (mock NOTES.md).
    let (api, _) = demo();
    let ledger = wait_ticket(api.workload_now(&object(
        ResourceKind::CronJob,
        "ledger-sync",
        "ledger-export",
    )))
    .unwrap();
    assert!(!ledger.suspended);
    let cart =
        wait_ticket(api.workload_now(&object(ResourceKind::CronJob, "checkout", "cart-cleanup")))
            .unwrap();
    assert!(cart.suspended);
    let api_now = wait_ticket(api.workload_now(&object(
        ResourceKind::Deployment,
        "checkout",
        "checkout-api",
    )))
    .unwrap();
    let names: Vec<_> = api_now.containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["api", "envoy"]);
}

#[test]
fn a_production_suspend_is_drafted_against_its_argo_application() {
    // derived: rule A11 (a change on production is a draft against the object's Git source) and
    // Argo CD's resource tracking annotation, `<application>:<group>/<kind>:<namespace>/<name>`
    // (argo-cd.readthedocs.io, "Resource Tracking", read 2026-12-12): the demo's prod-payments
    // CronJob carries `ledger-sync-prod:batch/CronJob:ledger-sync/ledger-export`, so the draft
    // goes to Application ledger-sync-prod, and nothing is applied.
    let (api, backend) = demo();
    let prod = ContextId("prod-payments".into());
    api.set_protected(&prod, true).unwrap();
    let change = McpChange::SuspendCronJob {
        target: ObjectRef {
            context: prod,
            ..object(ResourceKind::CronJob, "ledger-sync", "ledger-export")
        },
        suspend: true,
    };
    let ProductionDraft::PullRequest { draft, source } =
        wait_ticket(api.draft_pull_request(change, "Suspend CronJob?".into()))
    else {
        panic!("a draft");
    };
    assert_eq!(draft.target, "prod-payments/ledger-sync/ledger-export");
    let crate::GitSource::Delivery(crate::DeliverySource::ArgoApplication { name, .. }) = source
    else {
        panic!("the Argo CD Application, not {source:?}");
    };
    assert_eq!(name, "ledger-sync-prod");
    assert_eq!(backend.workload_actions(), Vec::new());
}
