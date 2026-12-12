//! Wave 40 workload actions through the whole app: Trigger now, Suspend and Resume on a `CronJob`
//! pane, Set image on a Deployment pane, a refused dry run, and the protected context (rule A11).
//!
//! provenance: derived from the "Workload actions" section of `design/mock/NOTES.md` (approved
//! 2026-12-12), `w40Confirm`, `w40Form` and `openProdPr40` in `design/mock/index.html`, and the
//! Decisions of `docs/plans/2026-12-12-wave-40-gaps.md` (1: Trigger now is not offered on a
//! protected context, Suspend, Resume and Set image are pull request drafts; 4: the Job is named
//! `<cronjob>-manual-HHMM`). The test clock reads 2027-01-15T08:00:00Z (`fixture_epoch`, 500 000
//! hours after the Unix epoch, 500 000 mod 24 = 8), so the Job is `ledger-export-manual-0800`.
//! Names and images are the demo fixtures'.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_support::{frames, running, shown};
use super::tests_w21_isolation::{H, id};
use super::*;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::{ActionBehavior, FixtureBackend};
use kubecortex_core::{ImageChange, QueryErrorKind, WorkloadAction};

/// The demo fixtures on the context bound to `alt` (2 is staging-eu, 3 is prod-payments).
fn open_on(backend: FixtureBackend, alt: Key) -> H {
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        Services::default(),
    )
    .with_zone(ClockZone::Utc)
    .with_protected([id("prod-payments")]);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the contexts", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(Modifiers::ALT, alt);
    wait_until(&mut h, "the context", |h| {
        shown(h, "Live, watching") || shown(h, "Partial")
    });
    h
}

fn see(h: &mut H, words: &str) {
    wait_until(h, words, |h| shown(h, words));
}

fn gone(h: &mut H, words: &str) {
    wait_until(h, &format!("{words} to go"), |h| !shown(h, words));
}

/// Presses the last button whose whole label is `words`, below the window's own buttons (a
/// dialog's button comes after the pane's of the same name).
fn press(h: &mut H, words: &str) {
    frames(h, 4);
    h.get_all_by_role_and_label(egui::accesskit::Role::Button, words)
        .rfind(|button| button.rect().top() > 48.0)
        .expect("a button")
        .click();
    frames(h, 4);
}

fn is_off(h: &H, words: &str) -> bool {
    h.get_all_by_role_and_label(egui::accesskit::Role::Button, words)
        .last()
        .expect("a button")
        .accesskit_node()
        .is_disabled()
}

fn open_row(h: &mut H, nav: NavItem, name: &str) {
    running(h).go(nav);
    see(h, name);
    h.get_all_by_label(name).next().expect("a row").click();
    wait_until(h, "the pane", |h| {
        shown(h, "Close details") || shown(h, "Close deployment")
    });
}

fn cron(context: &str, namespace: &str, name: &str) -> kubecortex_core::GatedPatchTarget {
    kubecortex_core::ObjectRef {
        context: id(context),
        namespace: Some(namespace.to_owned()),
        kind: kubecortex_core::ResourceKind::CronJob,
        name: name.to_owned(),
    }
    .patch_target()
}

// Trigger now: the name is fixed before the dry run and is the name created (Decision 4); the
// Helm owner gets the informational "Created outside Git" note; only Confirm creates the Job.
#[test]
fn trigger_now_creates_the_named_job() {
    let backend = FixtureBackend::demo();
    let mut h = open_on(backend.clone(), Key::Num2);
    open_row(&mut h, NavItem::CronJobs, "ledger-export");
    press(&mut h, "Trigger now");
    see(&mut h, "Trigger now?");
    see(&mut h, "Job ledger-sync/ledger-export-manual-0800");
    see(
        &mut h,
        "Created outside Git: the Job is not in Helm release ledger-sync's manifest.",
    );
    assert_eq!(backend.workload_actions(), Vec::new());
    press(&mut h, "Trigger now");
    gone(&mut h, "Trigger now?");
    assert_eq!(
        backend.workload_actions(),
        [(
            WorkloadAction::TriggerCronJob {
                job_name: "ledger-export-manual-0800".to_owned()
            },
            cron("staging-eu", "ledger-sync", "ledger-export")
        )]
    );
}

// Suspend (Helm-owned) and Resume (Flux-owned, suspended): the button follows the row's Suspended
// column; Resume warns about the missed run when no startingDeadlineSeconds is set.
#[test]
fn suspend_and_resume_follow_the_row() {
    let backend = FixtureBackend::demo();
    let mut h = open_on(backend.clone(), Key::Num2);
    open_row(&mut h, NavItem::CronJobs, "ledger-export");
    press(&mut h, "Suspend");
    see(&mut h, "Suspend CronJob?");
    see(&mut h, "Installed by Helm release ledger-sync.");
    press(&mut h, "Suspend CronJob");
    gone(&mut h, "Suspend CronJob?");
    open_row(&mut h, NavItem::CronJobs, "cart-cleanup");
    press(&mut h, "Resume");
    see(&mut h, "Resume CronJob?");
    see(&mut h, "It has no startingDeadlineSeconds");
    see(&mut h, "Managed by Flux Kustomization checkout.");
    press(&mut h, "Resume CronJob");
    gone(&mut h, "Resume CronJob?");
    assert_eq!(
        backend.workload_actions(),
        [
            (
                WorkloadAction::SuspendCronJob,
                cron("staging-eu", "ledger-sync", "ledger-export")
            ),
            (
                WorkloadAction::ResumeCronJob,
                cron("staging-eu", "checkout", "cart-cleanup")
            ),
        ]
    );
}

// Set image: the form starts from each container's image; Next shows the table, the rollout it
// starts and the dry run; only the changed container is patched.
#[test]
fn set_image_goes_form_then_confirmation() {
    let backend = FixtureBackend::demo();
    let mut h = open_on(backend.clone(), Key::Num2);
    open_row(&mut h, NavItem::Deployments, "checkout-api");
    press(&mut h, "Set image\u{2026}");
    see(&mut h, "now registry.example.com/checkout-api:4.12.0");
    see(&mut h, "now registry.example.com/envoy-sidecar:1.31.2");
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the image field of container api")
        .focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the image field of container api")
        .type_text("registry.example.com/checkout-api:4.12.1");
    h.run_steps(2);
    press(&mut h, "Next");
    see(&mut h, "Changes the image of container api");
    see(&mut h, "The rollout it starts");
    see(
        &mut h,
        "It does not check that the image exists or can be pulled.",
    );
    press(&mut h, "Set image");
    gone(&mut h, "Set image?");
    let done = backend.workload_actions();
    assert_eq!(done.len(), 1);
    assert_eq!(
        done[0].0,
        WorkloadAction::SetImage {
            changes: vec![ImageChange {
                container: "api".to_owned(),
                from: "registry.example.com/checkout-api:4.12.0".to_owned(),
                to: "registry.example.com/checkout-api:4.12.1".to_owned(),
            }]
        }
    );
}

// A refused dry run keeps the button off and puts the server's reason in the dialog.
#[test]
fn a_refused_dry_run_cannot_be_confirmed() {
    let quota = "exceeded quota: ledger-sync-quota, requested: count/jobs.batch=1";
    let backend = FixtureBackend::demo_with(|s| {
        s.actions = ActionBehavior::Reject(QueryErrorKind::Forbidden, quota.to_owned());
    });
    let mut h = open_on(backend.clone(), Key::Num2);
    open_row(&mut h, NavItem::CronJobs, "ledger-export");
    press(&mut h, "Trigger now");
    see(&mut h, quota);
    frames(&mut h, 4);
    assert!(is_off(&h, "Trigger now"));
    assert_eq!(backend.workload_actions(), Vec::new());
}

// Rule A11, Decision 1: on the protected context Trigger now says why it is not offered, and
// Suspend becomes a pull request draft to the Argo CD Application; nothing is applied.
#[test]
fn production_drafts_and_never_applies() {
    let backend = FixtureBackend::demo();
    let mut h = open_on(backend.clone(), Key::Num3);
    open_row(&mut h, NavItem::CronJobs, "ledger-export");
    press(&mut h, "Trigger now");
    see(&mut h, "a CronJob trigger is not offered there");
    h.key_press(Key::Escape);
    frames(&mut h, 6);
    press(&mut h, "Suspend");
    see(&mut h, "Production changes go through a pull request");
    see(&mut h, "Change: spec.suspend false to true");
    see(&mut h, "Argo CD Application ledger-sync-prod");
    assert_eq!(backend.workload_actions(), Vec::new());
}
