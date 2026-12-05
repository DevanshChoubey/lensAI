//! Wave 15: the list filter on the Helm releases screen, through the whole app over
//! `FixtureBackend::demo_with_helm`.
//!
//! provenance: derived from the approved mock (`design/mock/index.html` at 15fb0ad:
//! `SCREENS.helm`, `lfAny(r.name, r.chart, r.ns)`, `extraShown = lfAny("legacy-batch", "batch")`,
//! `noMatch("releases", total, false)`, the placeholder "Filter by release, chart or namespace",
//! and the capture keydown handler's `ArrowDown`/`Enter` branch; `design/mock/NOTES.md`, "List
//! filter on Argo CD, Flux, Secrets and Helm (Wave 15)"; shots `after-helm-filter.png`,
//! `after-helm-unreadable-filter.png`, `after-helm-nomatch.png`). The releases are the fixture's
//! (the mock's `HELM`): payments-gateway (payments, chart payments-gateway-7.0.0), edge-proxy
//! (ingress, edge-proxy-4.11.2), metrics-relay (monitoring, metrics-relay-0.8.4), ledger-sync
//! (ledger-sync, ledger-sync-1.9.0-rc2), and with `with_unreadable` the release legacy-batch
//! (batch) whose chart is unknown. Counts are hand-derived from them.

use super::rig::{Rig, open};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::HelmScenario;

fn listed(scenario: &HelmScenario) -> Rig {
    let mut r = open(scenario, false);
    r.wait_for("edge-proxy");
    r
}

/// Presses `/` and types `text` into the list filter.
fn filter(r: &mut Rig, text: &str) {
    r.h.key_press(egui::Key::Slash);
    r.h.run_steps(2);
    r.h.get_by_label("Filter releases").type_text(text);
    r.h.run_steps(3);
}

#[test]
fn the_field_names_what_it_matches() {
    let r = listed(&HelmScenario::mock());
    assert_eq!(
        r.h.get_by_label("Filter releases")
            .accesskit_node()
            .placeholder(),
        Some("Filter by release, chart or namespace")
    );
}

#[test]
fn matches_the_release_name() {
    let mut r = listed(&HelmScenario::mock());
    filter(&mut r, "ledger");
    r.h.get_by_label("1 of 4");
    assert!(r.shown("ledger-sync"));
    assert!(!r.shown("edge-proxy"));
}

#[test]
fn matches_the_chart() {
    // Only edge-proxy's chart is at 4.11; no name or namespace says so.
    let mut r = listed(&HelmScenario::mock());
    filter(&mut r, "4.11");
    r.h.get_by_label("1 of 4");
    assert!(r.shown("edge-proxy"));
    assert!(!r.shown("metrics-relay"));
}

#[test]
fn matches_the_namespace_while_the_list_spans_namespaces() {
    // metrics-relay lives in monitoring; its name does not say so.
    let mut r = listed(&HelmScenario::mock());
    filter(&mut r, "monitoring");
    r.h.get_by_label("1 of 4");
    assert!(r.shown("metrics-relay"));
    assert!(!r.shown("ledger-sync"));
}

#[test]
fn a_release_whose_chart_could_not_be_read_matches_on_name_and_namespace_and_counts() {
    let mut r = listed(&HelmScenario::mock().with_unreadable());
    filter(&mut r, "batch");
    r.h.get_by_label("1 of 5");
    assert!(r.shown("legacy-batch"), "{:?}", r.labels());
    assert!(!r.shown("edge-proxy"));
    // Its notice stays above the list whatever the filter hides.
    assert!(r.shown("1 release could not be read"));
}

#[test]
fn an_unknown_chart_is_never_matched() {
    // legacy-batch's chart cell says "unknown", but the chart is not known: nothing to match.
    let mut r = listed(&HelmScenario::mock().with_unreadable());
    filter(&mut r, "unknown");
    assert!(
        r.shown("No releases match \u{201c}unknown\u{201d}"),
        "{:?}",
        r.labels()
    );
    assert!(r.shown("The list has 5 releases"));
    assert!(r.shown("1 release could not be read"));
}

#[test]
fn a_filter_that_hides_every_release_says_so_with_the_total() {
    let mut r = listed(&HelmScenario::mock());
    filter(&mut r, "zz-nothing");
    assert!(r.shown("No releases match \u{201c}zz-nothing\u{201d}"));
    assert!(r.shown("The list has 4 releases"));
    r.h.get_all_by_label("Clear filter")
        .last()
        .expect("the card's button")
        .click();
    r.h.run_steps(3);
    assert!(r.shown("edge-proxy"));
}

#[test]
fn an_open_release_stays_open_when_the_filter_hides_its_row() {
    let mut r = listed(&HelmScenario::mock());
    r.select("payments-gateway");
    filter(&mut r, "ledger");
    r.h.get_by_label("1 of 4");
    assert!(r.shown("Close details"), "the pane closed");
    assert!(r.shown("Roll back"), "{:?}", r.labels());
}

#[test]
fn enter_from_the_field_opens_the_release_shown() {
    let mut r = listed(&HelmScenario::mock());
    filter(&mut r, "metrics");
    r.h.key_press(egui::Key::Enter);
    r.h.run_steps(4);
    assert!(!r.h.ctx.text_edit_focused(), "the field let go");
    r.wait_for("Close details");
    // metrics-relay is at revision 6; its previous one is 5 (the fixture's diff (5, 6)).
    r.wait_for("Roll back to 5");
}

#[test]
fn forbidden_has_no_filter() {
    let scenario = HelmScenario {
        secrets_forbidden: Some("secrets is forbidden".to_owned()),
        ..HelmScenario::mock()
    };
    let mut r = open(&scenario, false);
    r.wait_for("You cannot read Helm releases here");
    assert!(r.h.query_by_label("Filter releases").is_none());
}

#[test]
fn an_empty_list_has_no_filter() {
    let scenario = HelmScenario {
        releases: Vec::new(),
        ..HelmScenario::mock()
    };
    let mut r = open(&scenario, false);
    r.wait_for("No Helm releases in");
    assert!(r.h.query_by_label("Filter releases").is_none());
}
