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
use egui_kittest::kittest::Queryable;
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::Settings;

struct Fixed;

impl kubecortex_core::Clock for Fixed {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn open(screen: &str) -> H {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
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
    click(&mut h, "Hooks tab");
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
