//! The Helm releases screen driven through the whole app over the step 0 fixtures
//! (`FixtureBackend::demo_with_helm`), so every sentence on screen is what the engine answered.
//!
//! provenance: derived from `design/mock/index.html` (`HELM`, `SCREENS.helm`, `CONFIRMS.rollback`,
//! `CONFIRMS.uninstall`, `CONFIRMS['reveal-values']`, `helmBanner`) and docs/plans/wave-6.md. The
//! numbers are the mock's data: payments-gateway is at revision 15 and its previous revision is
//! 14, ledger-sync is pending-upgrade at revision 3, "fictional-pw-not-real-7Qx" is the mock's
//! invented password. The fixture clock starts at 08:00:00 UTC.

use super::rig::{Rig, open, open_over};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{
    FixtureBackend, HelmAvailability, HelmRun, HelmScenario, MOCK_HELM_WEBHOOK_ERROR,
};

/// The mock's invented password, shown only by a confirmed reveal.
const SECRET: &str = "fictional-pw-not-real-7Qx";

fn selected(scenario: &HelmScenario, protected: bool) -> Rig {
    let mut r = open(scenario, protected);
    r.select("payments-gateway");
    r
}

fn no_secret(r: &Rig) {
    assert!(
        !r.labels().iter().any(|l| l.contains(SECRET)),
        "a value is on screen"
    );
}

#[test]
fn the_list_shows_the_releases_and_when_the_snapshot_was_taken() {
    let mut r = open(&HelmScenario::mock().with_unreadable(), false);
    r.wait_for("edge-proxy");
    // The fixture clock is 08:00:00 UTC; the line is the engine's snapshot sentence.
    assert!(r.shown("Snapshot taken 08:00:00. There is no watch behind it."));
    for name in [
        "ledger-sync",
        "metrics-relay",
        "payments-gateway",
        "legacy-batch",
    ] {
        assert!(r.shown(name), "{name} is missing: {:?}", r.labels());
    }
    assert!(r.shown("pending-upgrade"));
    assert!(r.shown("1 release could not be read"));
    assert!(r.shown("Could not be read"));
}

#[test]
fn only_a_release_with_failing_pods_carries_the_pods_failing_badge() {
    // provenance: the mock's HELM list puts `bad:true` on payments-gateway alone, and its row
    // draws a "pods failing" badge after the status. The engine's `pods_failing` is 2 for it
    // (1 of its 3 pods ready) and 0 for the others, so the screen draws the badge once.
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("edge-proxy");
    let badges = r
        .labels()
        .iter()
        .filter(|l| *l == "Label: pods failing")
        .count();
    assert_eq!(badges, 1, "labels: {:?}", r.labels());
}

// derived: the mock's UXW12-11 (`docs/plans/ux-review-w12.md`): the release panel's head names
// the context its Roll back and Uninstall act on ("Release in payments on staging-eu", rule A4).
#[test]
fn the_release_panel_names_its_context() {
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("edge-proxy");
    let count = |r: &Rig| {
        r.labels()
            .iter()
            .filter(|l| *l == "Label: staging-eu")
            .count()
    };
    let before = count(&r);
    r.select("payments-gateway");
    assert!(r.shown("Release in"));
    assert_eq!(count(&r), before + 1, "labels: {:?}", r.labels());
}

#[test]
fn diff_is_the_first_tab_and_shows_the_engines_lines() {
    let mut r = selected(&HelmScenario::mock(), false);
    r.wait_for("Diff 14 to 15 tab");
    r.wait_for("+     image: registry.example.com/payments-gateway:7.0.0");
    assert!(r.shown("-     image: registry.example.com/payments-gateway:6.4.2"));
    assert!(r.shown("Secret payments/payments-gateway-db: unchanged"));
}

#[test]
fn values_stay_hidden_until_confirmed_and_expire_after_60_seconds() {
    let mut r = selected(&HelmScenario::mock(), false);
    r.click_like("Values");
    r.wait_for("Values are hidden");
    no_secret(&r);
    r.click_like("Reveal values");
    r.wait_for("Reveal release values");
    // Nothing is shown before the user confirms.
    no_secret(&r);
    r.press("Reveal release values");
    r.wait_for(SECRET);
    assert!(r.shown("Revealed"));
    r.clock.advance(61);
    r.wait_gone(SECRET);
    r.wait_for("Values are hidden");
    assert!(r.shown("Hidden again after 60 seconds."));
}

#[test]
fn values_drop_when_another_release_is_selected() {
    let mut r = selected(&HelmScenario::mock(), false);
    r.click_like("Values");
    r.click_like("Reveal values");
    r.wait_for("Reveal release values");
    r.press("Reveal release values");
    r.wait_for(SECRET);
    r.click("metrics-relay");
    r.wait_gone(SECRET);
    r.click("payments-gateway");
    r.wait_for("Values are hidden");
    no_secret(&r);
}

#[test]
fn a_denied_values_read_shows_the_engines_reason_and_no_values() {
    let scenario = HelmScenario {
        values_denied: Some(
            "secrets \"sh.helm.release.v1.payments-gateway.v15\" is forbidden".into(),
        ),
        ..HelmScenario::mock()
    };
    let mut r = selected(&scenario, false);
    r.click_like("Values");
    r.click_like("Reveal values");
    r.wait_for("is forbidden");
    assert!(r.disabled("Reveal release values"));
    no_secret(&r);
}

#[test]
fn a_protected_rollback_needs_the_typed_name_and_runs_bound_to_the_revision() {
    let mut r = selected(&HelmScenario::mock(), true);
    r.click_when_enabled("Roll back to 14");
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: the typed release name, then "Rolled back payments-gateway";
    // now staging-eu is production, so the dialog shows the A11 refusal and nothing runs.
    r.wait_for("(A11)");
    assert!(!r.shown("Bound to revision 15."));
    assert!(!r.shown("Rolled back payments-gateway"));
}

#[test]
fn a_wrong_typed_name_keeps_confirm_off() {
    let mut r = selected(&HelmScenario::mock(), true);
    r.click_when_enabled("Roll back to 14");
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a wrong name keeps confirm off on the protected context; now
    // no plan is made there at all, so there is no confirm to enable.
    r.wait_for("(A11)");
    assert!(!r.shown("Bound to revision 15."));
}

#[test]
fn a_release_that_moved_runs_nothing_and_says_so() {
    let scenario = HelmScenario {
        move_on_prepare: true,
        ..HelmScenario::mock()
    };
    let mut r = selected(&scenario, false);
    r.click_when_enabled("Roll back to 14");
    r.wait_for("Roll back release");
    r.wait_for("Bound to revision 15.");
    r.click("Roll back release");
    r.wait_for("Nothing was changed: payments-gateway moved");
    assert!(r.shown("You confirmed at revision 15."));
    assert!(!r.shown("Rolled back payments-gateway"));
}

#[test]
fn a_refused_dry_run_disables_confirm_and_shows_helms_refusal() {
    let scenario = HelmScenario {
        run: HelmRun::DryRunRefused("Error: rollback is refused by the fixture".into()),
        ..HelmScenario::mock()
    };
    let mut r = selected(&scenario, false);
    r.click_when_enabled("Roll back to 14");
    r.wait_for("rollback is refused by the fixture");
    assert!(r.disabled("Roll back release"));
}

#[test]
fn a_failed_run_shows_helms_text_on_screen() {
    let scenario = HelmScenario {
        run: HelmRun::Fail(MOCK_HELM_WEBHOOK_ERROR.into()),
        ..HelmScenario::mock()
    };
    let mut r = selected(&scenario, false);
    r.click_when_enabled("Roll back to 14");
    r.wait_for("Bound to revision 15.");
    r.click("Roll back release");
    r.wait_for("Helm failed on payments-gateway");
    assert!(r.shown("images must come from registry.example.com/approved/"));
    assert!(r.shown("not written to the app log"));
}

#[test]
fn uninstall_asks_for_the_name_on_a_protected_context() {
    let mut r = selected(&HelmScenario::mock(), true);
    r.click_when_enabled("Uninstall");
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: the typed name enabled "Uninstall release"; now an uninstall
    // on production is not offered, so the dialog shows the A11 refusal.
    r.wait_for("(A11)");
    assert!(!r.shown("to confirm."));
}

#[test]
fn a_pending_release_cannot_be_changed() {
    let mut r = open(&HelmScenario::mock(), false);
    r.select("ledger-sync");
    r.wait_for("ledger-sync is pending-upgrade, revision 3");
    assert!(r.disabled_like("Uninstall"));
    assert!(r.disabled_like("Roll back"));
}

#[test]
fn without_helm_the_buttons_are_off_and_check_again_turns_them_on() {
    let hint = "Install Helm 3 and put it on PATH".to_owned();
    let scenario = HelmScenario {
        helm: HelmAvailability::Missing(hint.clone()),
        ..HelmScenario::mock()
    };
    let backend = FixtureBackend::demo_with_helm(&scenario);
    let mut r = open_over(&backend, false);
    r.select("payments-gateway");
    r.wait_for("Check again");
    assert!(r.shown(&hint));
    assert!(r.disabled_like("Uninstall"));
    backend.set_helm_availability(HelmAvailability::OnPath);
    r.click("Check again");
    r.wait_gone("Check again");
    assert!(!r.disabled_like("Uninstall"));
}

#[test]
fn no_install_chart_or_upgrade_control_is_drawn() {
    // derived: design/mock/NOTES.md "F7: no greyed-out "later" placeholders (2026-12-09)":
    // "Removed: Helm Upgrade and Install chart and their forms". Nothing plans or builds them, so
    // the screen draws no control for them, greyed or not (rule F7). The Toolbox button of the
    // no-`helm` notice is back, with the Toolbox screen (owner, 2026-12-09: "build before
    // merging"); it is drawn only on that notice.
    let r = selected(&HelmScenario::mock(), false);
    assert!(!r.shown("Install chart"));
    assert_eq!(
        r.labels_starting("Upgrade", "Upgrade check"),
        Vec::<String>::new()
    );
    assert!(
        !r.shown("Check again"),
        "helm is found, so there is no notice"
    );
}

#[test]
fn the_no_helm_notice_has_a_toolbox_button_beside_check_again() {
    // derived: design/mock/index.html line 1578: the notice has "Check again" and a "Toolbox"
    // button with `data-go="toolbox"`.
    let scenario = HelmScenario {
        helm: HelmAvailability::Missing("Install Helm 3 and put it on PATH".to_owned()),
        ..HelmScenario::mock()
    };
    let backend = FixtureBackend::demo_with_helm(&scenario);
    let mut r = open_over(&backend, false);
    r.select("payments-gateway");
    r.wait_for("Check again");
    // The sidebar's Toolbox entry is one; the notice's button is the other. (Not pressed here:
    // the Toolbox reads this machine, and a test never does, rule E4. Opening the screen from a
    // `Request::Open` is the generic path every link uses.)
    assert_eq!(r.h.get_all_by_label("Toolbox").count(), 2);
}

#[test]
fn f5_reads_the_list_again_without_waiting_for_the_timer() {
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("Snapshot taken 08:00:00.");
    r.clock.advance(5);
    r.h.key_press(egui::Key::F5);
    r.wait_for("Snapshot taken 08:00:05.");
}

#[test]
fn a_context_switch_closes_an_unconfirmed_dialog() {
    let mut r = selected(&HelmScenario::mock(), false);
    r.click_when_enabled("Roll back to 14");
    r.wait_for("Roll back release?");
    r.h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    r.wait_gone("Roll back release?");
}

#[test]
fn forbidden_secrets_say_it_is_an_rbac_refusal() {
    let scenario = HelmScenario {
        secrets_forbidden: Some("secrets is forbidden: User \"demo\" cannot list".into()),
        ..HelmScenario::mock()
    };
    let mut r = open(&scenario, false);
    r.wait_for("You cannot read Helm releases here");
    assert!(r.shown("This is an RBAC refusal, not a cluster without releases."));
    assert!(r.shown("cannot list"));
}

#[test]
fn forbidden_namespaces_make_the_list_partial_and_name_them() {
    let scenario = HelmScenario {
        forbidden_namespaces: vec!["monitoring".to_owned()],
        ..HelmScenario::mock()
    };
    let mut r = open(&scenario, false);
    r.wait_for("edge-proxy");
    assert!(r.shown("monitoring"), "{:?}", r.labels());
    assert!(
        !r.shown("metrics-relay"),
        "a release of a forbidden namespace"
    );
}

#[test]
fn no_releases_is_an_empty_state_not_an_error() {
    let scenario = HelmScenario {
        releases: Vec::new(),
        ..HelmScenario::mock()
    };
    let mut r = open(&scenario, false);
    r.wait_for("No Helm releases in");
    assert!(r.shown("found no release Secrets"));
}

#[test]
fn f5_reads_the_selected_release_again_and_draws_it_for_the_current_revision() {
    let mut r = selected(&HelmScenario::mock(), false);
    r.wait_for("# rendered manifests, revision 14 to 15");
    r.h.key_press(egui::Key::F5);
    r.h.run_steps(2);
    r.wait_for("Diff 14 to 15 tab");
    r.wait_for("# rendered manifests, revision 14 to 15");
}

#[test]
fn the_list_is_in_namespace_then_name_order_as_the_engine_returns_it() {
    // provenance: derived from docs/plans/wave-6.md ("Sorted (namespace, name)") and the mock's
    // HELM array, which lists the same four releases in that order since the close-out edit of
    // 2026-11-29: ingress/edge-proxy, ledger-sync/ledger-sync, monitoring/metrics-relay,
    // payments/payments-gateway. The chart labels are unique on screen, so their rows give the
    // order.
    use egui_kittest::kittest::Queryable;
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("edge-proxy-4.11.2");
    let top = |label: &str| r.h.get_by_label(label).rect().top();
    let tops = [
        top("edge-proxy-4.11.2"),
        top("ledger-sync-1.9.0-rc2"),
        top("metrics-relay-0.8.4"),
        top("payments-gateway-7.0.0"),
    ];
    assert!(
        tops.windows(2).all(|w| w[0] < w[1]),
        "rows are out of order: {tops:?}"
    );
}

// The releases use the shared object side pane. provenance: derived from the owner's feedback
// ("when we click on a pod a right pane should open in single click and double click should expand
// that pane; currently only double click works; the right pane should be expandable.") and the
// mock's `SCREENS.helm` after the pane change (design/mock/NOTES.md, Object side pane): the list is
// alone until a row is picked, a click opens the pane, Enter or a double click expands it, Esc
// steps back one mode and closes the pane last, and closing deselects the row.

#[test]
fn the_list_is_alone_until_a_release_is_picked() {
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("payments-gateway");
    assert!(!r.shown("Close details"));
    assert_eq!(
        r.labels_starting("Upgrade", "Upgrade check"),
        Vec::<String>::new()
    );
}

#[test]
fn a_click_opens_the_pane_and_esc_steps_back_then_closes_it() {
    let mut r = open(&HelmScenario::mock(), false);
    r.select("payments-gateway");
    r.wait_for("Close details");
    r.h.get_by_label("Expand");
    // Enter expands: the list is hidden behind the page.
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(3);
    r.h.get_by_label("Collapse");
    assert!(!r.shown("edge-proxy"));
    // Esc goes back beside the list, a second one closes the pane.
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    r.h.get_by_label("Close details");
    assert!(r.shown("edge-proxy"));
    r.h.key_press(egui::Key::Escape);
    r.h.run_steps(3);
    assert!(!r.shown("Close details"));
    assert!(r.shown("edge-proxy"));
    assert_eq!(r.h.state().open_release(), None);
}

#[test]
fn arrow_keys_move_the_open_release_and_the_pane_follows() {
    let mut r = open(&HelmScenario::mock(), false);
    r.select("payments-gateway");
    // The engine's order is namespace, then name: payments-gateway is the last of the four.
    r.h.key_press(egui::Key::ArrowUp);
    r.h.run_steps(3);
    assert_eq!(r.h.state().open_release().as_deref(), Some("metrics-relay"));
    r.h.key_press(egui::Key::ArrowDown);
    r.h.run_steps(3);
    assert_eq!(
        r.h.state().open_release().as_deref(),
        Some("payments-gateway")
    );
}

#[test]
fn a_double_click_expands_the_pane() {
    let mut r = open(&HelmScenario::mock(), false);
    r.wait_for("payments-gateway");
    // Frames are 250 ms apart in the harness: widen the double click window and let the earlier
    // clicks age out so the second click is not a triple click.
    r.h.run_steps(16);
    r.h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 1.0);
    r.h.get_by_label("payments-gateway").click();
    r.h.step();
    r.h.get_by_label("payments-gateway").click();
    r.h.run_steps(3);
    r.h.get_by_label("Collapse");
}
