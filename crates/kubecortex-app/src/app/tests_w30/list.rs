//! The `GitOps` applications list's Wave 30 parts over the demo's `staging-eu` (Alt+2).
//!
//! provenance: derived from the Wave 29 mock (`design/mock/index.html`, `w29ListApps`,
//! `w29ListSources`, `w29RowAct`, `W29_SORT`; owner approved 2026-12-06), worked by hand over the
//! demo fixture (`kubecortex-api/src/fixture_backend/delivery.rs`, `delivery_data.rs`): the
//! `GitRepository` `flux-system` has `spec.url` `https://git.example.com/shop/fleet.git`; the
//! `HelmReleases` `ingress` and `legacy-chart` in `flux-system` set no `spec.targetNamespace`,
//! so Flux deploys them to `flux-system` (fluxcd.io/flux/components/helm/helmreleases/, read
//! 2026-12-07); the five Kustomizations set none either, and Flux gives them no default.

use super::support::{TALL, click, go, opened, shown, wait_for};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

fn list() -> super::support::H {
    list_in(TALL)
}

/// The list in a window of `size`.
fn list_in(size: egui::Vec2) -> super::support::H {
    let mut h = opened(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        size,
        egui::Key::Num2,
    );
    go(&mut h, "GitOps applications");
    wait_for(&mut h, "legacy-chart");
    wait_for(&mut h, "team-apps");
    h
}

#[test]
fn sources_mode_has_the_url_column() {
    let mut h = list();
    click(&mut h, "Sources");
    wait_for(&mut h, "Fetched");
    assert!(shown(&h, "URL"));
    assert!(shown(&h, "https://git.example.com/shop/fleet.git"));
}

#[test]
fn the_destination_facet_counts_the_helmreleases_namespace() {
    let mut h = list();
    // Destination namespace: only the two HelmReleases have one, flux-system.
    click(&mut h, "flux-system (2)");
    assert!(shown(&h, "ingress") && shown(&h, "legacy-chart"));
    assert!(!shown(&h, "infra") && !shown(&h, "catalog"));
}

/// Clicks the widget named exactly `name` (an action button's accessible name).
fn press(h: &mut super::support::H, name: &str) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label(name).click();
    h.run_steps(4);
}

#[test]
fn a_rows_sync_button_opens_the_sync_confirmation_not_the_pane() {
    // `w29RowAct`: an Application's row has Sync, which confirms like the pane's (rule A4).
    let mut h = list();
    press(&mut h, "Sync catalog");
    super::super::tests::wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert_eq!(h.state().ops_dialog().as_deref(), Some("Sync application"));
    assert!(
        !shown(&h, "Close details"),
        "the click is the button's, not the row's"
    );
}

#[test]
fn a_flux_rows_reconcile_button_confirms_and_is_off_while_suspended() {
    // `w29RowAct`: a Flux row has Reconcile, disabled when `spec.suspend` is true (nightly,
    // legacy-chart in the demo).
    let mut h = list();
    press(&mut h, "Reconcile nightly");
    assert_eq!(
        h.state().ops_dialog(),
        None,
        "a suspended object asks nothing"
    );
    press(&mut h, "Reconcile infra");
    super::super::tests::wait_until(&mut h, "the confirmation", |h| {
        h.state().ops_dialog().is_some()
    });
    assert!(
        h.state()
            .ops_dialog()
            .is_some_and(|t| t.starts_with("Reconcile")),
        "{:?}",
        h.state().ops_dialog()
    );
    assert!(!shown(&h, "Close details"));
}

#[test]
fn an_applicationset_row_has_no_action_button() {
    let h = list();
    assert!(!shown(&h, "Sync team-apps") && !shown(&h, "Reconcile team-apps"));
}

#[test]
fn the_project_and_activity_headers_sort_and_most_urgent_first_returns() {
    // By hand over the demo: every Application is in project `default`, the ApplicationSet's
    // template too; Flux objects have none and go last. Activity: `checkout` is the only object
    // with a recorded time (its operation finished 2026-11-30T08:01:00Z), so it comes first.
    let mut h = list();
    click(&mut h, "Project");
    assert!(shown(&h, "Sorted by project"));
    let top = |h: &super::support::H, name: &str| {
        use egui_kittest::kittest::Queryable;
        h.get_all_by_label(name)
            .next_back()
            .expect("row")
            .rect()
            .min
            .y
    };
    assert!(
        top(&h, "catalog") < top(&h, "infra"),
        "a project before none"
    );
    click(&mut h, "Activity");
    assert!(shown(&h, "Sorted by latest activity"));
    assert!(top(&h, "checkout") < top(&h, "catalog"));
    click(&mut h, "Most urgent first");
    assert!(!shown(&h, "Sorted by"));
    assert!(top(&h, "infra") < top(&h, "catalog"));
}

#[test]
fn at_1600_wide_every_mock_column_and_the_row_action_are_drawn() {
    // The Wave 29 mock's list (`w29ListApps`) draws Name, Project, Sync, Health, Source and
    // Activity, and `w29RowAct` adds each row's action, in a 1600-wide window. None may be
    // hidden by the fitter ("N column(s) hidden").
    use egui_kittest::kittest::Queryable;
    let mut h = opened(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        egui::vec2(1600.0, 1000.0),
        egui::Key::Num2,
    );
    go(&mut h, "GitOps applications");
    // The most urgent rows, near the top: the 1000-high window does not reach the last ones.
    wait_for(&mut h, "infra");
    wait_for(&mut h, "checkout");
    assert!(!shown(&h, "column hidden"), "no column is hidden");
    assert!(!shown(&h, "columns hidden"), "no column is hidden");
    for title in ["Name", "Project", "Sync", "Health", "Source", "Activity"] {
        assert!(
            h.query_all_by_label(title).next().is_some(),
            "the {title} header is drawn"
        );
    }
    assert!(shown(&h, "Sync checkout"), "an Application's row action");
    assert!(shown(&h, "Reconcile infra"), "a Kustomization's row action");
}
