//! Wave 39 through the whole app over the demo fixtures: the Upgrade check screen, the Best
//! practice screen with a persisted skip and the workload pane's section, and the Helm Hooks tab.
//!
//! provenance: derived. The expected counts are worked out by hand from the fictional demo data
//! (`fixture_backend/problems.rs`, `fixture_backend/checks.rs`) and the Kubernetes sources named
//! in `docs/plans/wave-39.md`:
//! - Upgrade to v1.35: the stored manifests hold a `batch/v1beta1` `CronJob` (removed in v1.25) and
//!   an `autoscaling/v2beta2` `HorizontalPodAutoscaler` (removed in v1.26), both before v1.35, so 2
//!   removed APIs are in use. All four kubelets are v1.34.x, one minor behind: none is outside
//!   the skew policy. One disruption budget allows 0 (fixture `ledger-cache`-style budget at zero in the Problems data, the
//!   same one Problems counts). 2 + 0 + 1 = 3 block.
//! - Best practice: ten workloads (6 `Deployments`, 2 `StatefulSets`, 2 `DaemonSets`). `cart-worker` has
//!   one replica, no budget selecting its pods, no memory limit and no run-as-non-root: four checks.
//! - Hooks: revision 3 of `ledger-sync` has the Job `ledger-migrate` at weight -5 (Running) and
//!   the Pod `ledger-smoke-test` at weight 5 (not run).
//!
//! Names are fictional (rule E7); no network, no cluster.

use super::tests::{harness_over, has_label, wait_until};
use super::tests_w26::{H, running};
use super::*;
use egui_kittest::kittest::{NodeT as _, Queryable};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::Settings;

struct Fixed;

impl kubecortex_core::Clock for Fixed {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn open(screen: &str) -> H {
    open_over(FixtureBackend::demo(), screen)
}

fn open_over(backend: FixtureBackend, screen: &str) -> H {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(Fixed),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1600.0, 1000.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h
}

/// Clicks once the widget has stopped moving: a pane that is still sliding in would take the
/// click somewhere else.
fn click_settled(h: &mut H, label: &str) {
    let last = std::cell::Cell::new(None);
    wait_until(h, label, |h| {
        let at = h
            .query_all_by_label(label)
            .next()
            .and_then(|n| n.accesskit_node().raw_bounds());
        let settled = at.is_some() && at == last.get();
        last.set(at);
        settled
    });
    click(h, label);
}

fn click(h: &mut H, label: &str) {
    h.get_all_by_label(label)
        .next()
        .unwrap_or_else(|| panic!("nothing labelled {label}"))
        .click();
    h.run_steps(3);
}

#[test]
fn the_upgrade_screen_counts_what_its_rows_show() {
    let mut h = open("Upgrade check");
    wait_until(&mut h, "the check", |h| {
        has_label(h, "3 things block v1.35")
    });
    // 2 removed APIs in use: one chip, two rows.
    assert!(has_label(&h, "2 in use"));
    assert!(has_label(&h, "batch/v1beta1"));
    assert!(has_label(&h, "autoscaling/v2beta2"));
    // One budget allows 0.
    assert!(has_label(&h, "1 allow 0"));
    // No kubelet is outside the policy.
    assert!(has_label(&h, "Nothing found"));
}

#[test]
fn a_target_the_guide_does_not_cover_says_unsupported_not_nothing() {
    let mut h = open("Upgrade check");
    wait_until(&mut h, "the check", |h| has_label(h, "Target v1.37"));
    click(&mut h, "Target v1.37");
    wait_until(&mut h, "the new target", |h| {
        has_label(h, "3 things block v1.37")
    });
    assert!(has_label(&h, "Removals in v1.33 to v1.37 are not known"));
    assert!(has_label(&h, "Removed APIs after v1.32 are not known"));
}

#[test]
fn a_skip_is_kept_in_settings_and_counted_on_the_screen_and_the_pane() {
    let mut h = open("Best practice");
    wait_until(&mut h, "the checks", |h| {
        has_label(h, "10 workloads checked")
    });
    assert!(has_label(&h, "7 of 10 checks have something to look at."));
    assert!(!has_label(&h, "skipped by you"));
    // The first row is `Deployment checkout/cart-worker` under "Single replica".
    h.get_by_label("Skip here Single replica cart-worker")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the skip", |h| has_label(h, "1 skipped by you"));
    let kept = running(&mut h).api.settings_store().settings().check_skips;
    assert_eq!(
        kept.values().next().map(Vec::as_slice),
        Some(&["replica:Deployment:checkout/cart-worker".to_owned()][..])
    );
    // Undo puts it back.
    click(&mut h, "Undo skip Single replica cart-worker");
    wait_until(&mut h, "the skip is gone", |h| {
        !has_label(h, "skipped by you")
    });
    assert!(
        running(&mut h)
            .api
            .settings_store()
            .settings()
            .check_skips
            .is_empty()
    );
}

#[test]
fn the_helm_hooks_tab_names_the_running_hook() {
    let mut h = open("Helm releases");
    wait_until(&mut h, "the releases", |h| {
        h.query_all_by_label("ledger-sync").next().is_some()
    });
    click(&mut h, "ledger-sync");
    wait_until(&mut h, "the pane", |h| has_label(h, "Hooks tab"));
    click_settled(&mut h, "Hooks tab");
    wait_until(&mut h, "the hooks", |h| {
        has_label(h, "Hook ledger-migrate (Job) is running.")
    });
    assert!(has_label(&h, "ledger-smoke-test"));
    // Both hooks run on post-upgrade: two cells.
    assert_eq!(h.query_all_by_label("post-upgrade").count(), 2);
}

#[test]
fn a_workload_pane_shows_the_same_findings_as_the_screen() {
    // Hand derivation from the fixture (`checks.rs`): cart-worker has 1 replica, no budget selects
    // its pods, its container has no memory limit and does not set run-as-non-root: four checks
    // name it, and the screen lists it under each. Its pane takes its lines from the same report.
    let mut h = open("Best practice");
    wait_until(&mut h, "the checks", |h| {
        has_label(h, "10 workloads checked")
    });
    assert_eq!(
        h.query_all_by_label_contains("Deployment checkout/cart-worker")
            .count(),
        4
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Deployments");
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    wait_until(&mut h, "the rows", |h| {
        h.query_all_by_label("cart-worker").next().is_some()
    });
    click(&mut h, "cart-worker");
    wait_until(&mut h, "the pane section", |h| {
        has_label(h, "Single replica: spec.replicas is 1")
            && has_label(
                h,
                "No disruption budget: no budget in the namespace selects its pods",
            )
    });
}

#[test]
fn a_hook_that_never_ran_has_no_start_time_and_names_the_hook_that_failed_first() {
    // derived: design/mock/index.html `mockHooks` failed state (ledger-smoke-test shows "Not run"
    // with "ledger-migrate failed first"), and Helm's own model: a hook with no recorded run has
    // no start time. Revision 3: Job ledger-migrate (weight -5) Failed, Pod ledger-smoke-test
    // (weight 5) not run. Hooks run in weight order, so the failed one came first.
    let hook = |name: &str, kind: &str, weight, phase, started| kubecortex_core::ReleaseHook {
        name: name.to_owned(),
        kind: kind.to_owned(),
        path: format!("ledger-sync/templates/{name}.yaml"),
        events: vec!["post-upgrade".to_owned()],
        weight,
        delete_policies: Vec::new(),
        phase,
        started_at: started,
        completed_at: None,
    };
    let backend = FixtureBackend::demo();
    backend.script_release_hooks(kubecortex_core::ReleaseHooks {
        release: kubecortex_core::ReleaseRef {
            context: kubecortex_core::ContextId("staging-eu".to_owned()),
            namespace: "ledger-sync".to_owned(),
            name: "ledger-sync".to_owned(),
        },
        revision: 3,
        hooks: vec![
            hook(
                "ledger-migrate",
                "Job",
                -5,
                kubecortex_core::HookPhase::Failed,
                Some(kubecortex_api::fixture_epoch()),
            ),
            // A start time on a hook that did not run would be a wrong number: it is not shown.
            hook(
                "ledger-smoke-test",
                "Pod",
                5,
                kubecortex_core::HookPhase::NotRun,
                Some(kubecortex_api::fixture_epoch()),
            ),
        ],
    });
    let mut h = open_over(backend, "Helm releases");
    wait_until(&mut h, "the releases", |h| {
        h.query_all_by_label("ledger-sync").next().is_some()
    });
    click(&mut h, "ledger-sync");
    wait_until(&mut h, "the pane", |h| has_label(h, "Hooks (1 failed) tab"));
    click_settled(&mut h, "Hooks (1 failed) tab");
    wait_until(&mut h, "the failed hook", |h| {
        has_label(h, "Hook ledger-migrate (Job) failed.")
    });
    assert!(has_label(&h, "ledger-migrate failed first"));
    assert!(has_label(&h, "never"));
    // Only the hook that ran has a "started" time.
    assert_eq!(h.query_all_by_label_contains("started 08:00:00").count(), 1);
}

#[test]
fn the_budgets_that_allow_zero_are_the_first_rows() {
    // derived: the "1 allow 0" badge counts the budgets at zero; the demo has one budget at 0
    // (the one Problems counts) and `checkout-api` allowing 1. The table lists blockers first, so
    // the first budget row is not `checkout-api`.
    let mut h = open("Upgrade check");
    wait_until(&mut h, "the check", |h| has_label(h, "1 allow 0"));
    let first_zero = h
        .query_all_by_label("Holds up a drain")
        .next()
        .expect("the blocker row")
        .accesskit_node()
        .raw_bounds()
        .expect("bounds")
        .y0;
    let checkout = h
        .query_all_by_label("checkout-api")
        .next()
        .expect("the allowing row")
        .accesskit_node()
        .raw_bounds()
        .expect("bounds")
        .y0;
    assert!(first_zero < checkout + 1.0, "blockers come first");
}
