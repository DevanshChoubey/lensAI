//! A cluster with Argo CD and no Flux (the owner's report on the Wave 30 build, 2026-12-07: the
//! list showed "Part of the list is not read / Flux Kustomization: 404 page not found").
//!
//! provenance: derived. A 404 on a list or watch means the API server routes no such resource:
//! the CRD is not installed (`kube_backend/classify.rs`, observed text "404 page not found").
//! The Wave 29 mock's not-installed state (`design/mock/index.html`, `dv=notinst`): the list's
//! header says "Flux is not installed", the home card is the quiet `w29dc off` "Not installed in
//! <context>", and no warning is drawn. `demo_without_flux_served` keeps `staging-eu`'s Argo CD
//! objects (`checkout` among them).

use super::support::{TALL, click_containing, go, opened, shown, wait_for};
use kubecortex_api::FixtureBackend;

fn list(backend: FixtureBackend) -> super::support::H {
    let mut h = opened(backend, TALL, egui::Key::Num2);
    go(&mut h, "GitOps applications");
    wait_for(&mut h, "checkout");
    h
}

fn no_failure_shown(h: &super::support::H) {
    for text in [
        "404",
        "page not found",
        "could not be read",
        "Part of the list is not read",
    ] {
        assert!(!shown(h, text), "{text:?} is not drawn");
    }
}

#[test]
fn without_flux_the_list_shows_argo_cd_and_no_warning() {
    let mut h = list(FixtureBackend::demo_without_flux_served());
    wait_for(&mut h, "Flux is not installed");
    no_failure_shown(&h);
    assert!(
        shown(&h, "Flux: not installed in staging-eu"),
        "the Tool facet"
    );
}

#[test]
fn flux_watches_answering_404_mean_not_installed_whatever_presence_said() {
    // Presence (read when the context opened) says installed here: the 404s say Flux is not.
    let mut h = list(FixtureBackend::demo_flux_unrouted());
    wait_for(&mut h, "Flux is not installed");
    no_failure_shown(&h);
}

#[test]
fn without_flux_the_home_card_is_the_quiet_not_installed_state() {
    let mut h = opened(
        FixtureBackend::demo_without_flux_served(),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "Delivery");
    wait_for(&mut h, "Needs attention");
    assert!(shown(&h, "Not installed in staging-eu"));
    no_failure_shown(&h);
}

#[test]
fn flux_watches_answering_404_make_the_home_card_not_installed() {
    // Derived: every Flux watch answered 404 while presence said installed: the card is the
    // quiet not-installed state, never a count of nothing.
    let mut h = opened(FixtureBackend::demo_flux_unrouted(), TALL, egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for(&mut h, "Not installed in staging-eu");
    no_failure_shown(&h);
}

#[test]
fn without_flux_the_flux_resources_screen_says_not_installed_quietly() {
    // Derived: the Flux resources screen (Wave 15) over the same 404s says Flux is not installed,
    // never "could not be listed" with the HTTP text.
    let mut h = opened(FixtureBackend::demo_flux_unrouted(), TALL, egui::Key::Num2);
    go(&mut h, "Flux resources");
    wait_for(&mut h, "Flux is not installed in staging-eu");
    no_failure_shown(&h);
    assert!(!shown(&h, "could not be listed"), "no failure notice");
}

#[test]
fn a_refused_tool_is_one_line_and_its_words_open_in_the_side_pane() {
    let mut h = list_flux_only_refused();
    wait_for(&mut h, "Argo CD cannot be listed (refused)");
    assert!(!shown(&h, "Part of the list is not read"), "no banner");
    click_containing(&mut h, "Argo CD cannot be listed (refused)");
    wait_for(&mut h, "Close details");
}

fn list_flux_only_refused() -> super::support::H {
    use kubecortex_core::{Access, CrdSeen, OperatorFamily};
    let refused = CrdSeen::Present {
        served: OperatorFamily::ArgoCd
            .known_versions()
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
        access: Access::Forbidden,
    };
    let mut h = opened(
        FixtureBackend::demo_without_argo(&refused),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "GitOps applications");
    wait_for(&mut h, "legacy-chart");
    h
}
