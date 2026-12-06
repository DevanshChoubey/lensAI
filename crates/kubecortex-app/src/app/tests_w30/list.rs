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
    let mut h = opened(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        TALL,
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
