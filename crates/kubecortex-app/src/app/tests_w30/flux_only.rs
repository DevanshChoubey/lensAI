//! A cluster with Flux and no readable Argo CD (the bug Wave 29 left: "The list still needs Argo
//! CD", `docs/plans/wave-29.md`, Deferred).
//!
//! provenance: derived from the Wave 29 mock (`design/mock/index.html`): `w29Items` lists Argo CD
//! and Flux objects side by side and `SCREENS["argo-apps"]` names a tool that cannot be read in
//! one line ("Flux is not installed", "Flux cannot be listed") instead of blanking the list; the
//! Argo CD wording mirrors that. Wave 30 follow-up (owner, 2026-12-07): a tool that is not
//! installed is quiet (the header's "Argo CD is not installed", no line in the list), and a
//! refused one is one compact issue line ("... cannot be listed (refused)"), the server's words
//! behind a click. `demo_without_argo` keeps `staging-eu`'s Flux objects:
//! Kustomizations `apps`, `infra`, `nightly`, `fresh`, `syncing` and `HelmReleases` `ingress`,
//! `legacy-chart` (`fixture_backend/delivery.rs`, `delivery_data.rs`), so 7 objects.

use super::support::{TALL, click_containing, go, opened, shown, wait_for};
use egui_kittest::kittest::Queryable;
use kubecortex_api::FixtureBackend;
use kubecortex_core::{Access, CrdSeen, OperatorFamily};

const FLUX_NAMES: [&str; 7] = [
    "apps",
    "infra",
    "nightly",
    "fresh",
    "syncing",
    "ingress",
    "legacy-chart",
];

fn forbidden() -> CrdSeen {
    CrdSeen::Present {
        served: OperatorFamily::ArgoCd
            .known_versions()
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
        access: Access::Forbidden,
    }
}

#[test]
fn without_argo_cd_the_list_shows_the_flux_objects_and_one_line() {
    let mut h = opened(
        FixtureBackend::demo_without_argo(&CrdSeen::Absent),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "GitOps applications");
    wait_for(&mut h, "legacy-chart");
    for name in FLUX_NAMES {
        assert!(shown(&h, name), "{name} is listed");
    }
    assert!(shown(&h, "Argo CD is not installed"));
    assert!(
        !shown(&h, "could not be read"),
        "not installed is not a failure"
    );
    // The tiles count the Flux objects only: All = 7.
    assert!(shown(&h, "7\nAll"));
}

#[test]
fn with_argo_cd_forbidden_the_list_shows_the_flux_objects_and_the_refusal() {
    let mut h = opened(
        FixtureBackend::demo_without_argo(&forbidden()),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "GitOps applications");
    wait_for(&mut h, "legacy-chart");
    for name in FLUX_NAMES {
        assert!(shown(&h, name), "{name} is listed");
    }
    assert!(shown(&h, "Argo CD cannot be listed"));
    assert!(shown(&h, "Argo CD cannot be listed (refused)"));
    assert!(
        !shown(&h, "is forbidden"),
        "the server's words wait behind a click"
    );
}

#[test]
fn the_home_flux_count_lands_on_a_list_that_is_not_empty() {
    let mut h = opened(
        FixtureBackend::demo_without_argo(&CrdSeen::Absent),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "Delivery");
    wait_for(&mut h, "Needs attention");
    // Flux: 7 objects (the card's count, Wave 29). The card is drawn once its count has come in;
    // click it once it stays put.
    crate::test_support::wait_still(&mut h, "the Flux card's 7 Objects", |h| {
        h.query_all_by_label_contains("7\nObjects")
            .next()
            .map(|n| n.rect())
    });
    click_containing(&mut h, "7\nObjects");
    wait_for(&mut h, "legacy-chart");
    for name in FLUX_NAMES {
        assert!(shown(&h, name), "{name} is listed");
    }
}
