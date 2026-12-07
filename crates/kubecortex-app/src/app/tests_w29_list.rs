//! provenance: derived from the Wave 29 mock (`design/mock/index.html`, block "Wave 29 (2026-12-06)",
//! `SCREENS["argo-apps"]`, `w29ListApps`, `w29Tiles`, `w29Bar`, `w29Facets`, `w29ListSources`,
//! `w29ListProjects`; owner approved 2026-12-06). Expected numbers are worked out by hand from
//! the demo fixture (`kubecortex-api/src/fixture_backend/delivery.rs` and `delivery_data.rs`), never
//! copied from a run of the code.
//!
//! The `GitOps` applications list through the whole app. `staging-eu` (Alt+2) lists 15 objects:
//! 7 Argo CD Applications (`catalog` Healthy/Synced, `checkout` Progressing/OutOfSync, `search`
//! Degraded/OutOfSync, `batch-jobs` Suspended/Synced, `legacy-api` Missing/OutOfSync, `mystery`
//! Unknown/Unknown, `preview-7` Hibernating/Synced, every one in project `default`), 1
//! `ApplicationSet` (`team-apps`, template project `default`), 5 Kustomizations in `flux-system`
//! (`apps` Ready, `infra` Ready False, `nightly` suspended, `fresh` no Ready condition, `syncing`
//! Ready Unknown) and 2 `HelmReleases` (`ingress` Ready, `legacy-chart` suspended).
//!
//! The mock's tiles (`W29_TILE`): Out of sync = sync `OutOfSync` = checkout, search, legacy-api (3);
//! Degraded or failing = search, infra (2); Suspended = batch-jobs, nightly, legacy-chart (3);
//! Progressing = checkout, syncing (2). The mock's urgency (`w29Rank`): a failed apply first
//! (infra), then Degraded (search), Missing (legacy-api), `OutOfSync` (checkout), Suspended
//! (batch-jobs, legacy-chart, nightly), ..., settled last (catalog).

use super::tests::{TestClock, harness_over, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, App>;

/// Tall enough for all 15 rows under the tiles: the table only draws the rows in view.
const SIZE: egui::Vec2 = egui::vec2(1600.0, 1700.0);

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens `screen` through the Go to palette (the sidebar is taller than the window).
fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// staging-eu's `GitOps` applications list, every object read.
fn list() -> H {
    list_over(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        SIZE,
    )
}

/// staging-eu's `GitOps` applications list over `backend` in a window of `size`.
fn list_over(backend: FixtureBackend, size: egui::Vec2) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, size);
    wait_until(&mut h, "the context list", |h| {
        super::tests::has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the context", |h| {
        super::tests::has_label(h, "Live, watching")
    });
    go(&mut h, "GitOps applications");
    if size == SIZE {
        wait_until(&mut h, "every row", |h| {
            shown(h, "team-apps") && shown(h, "legacy-chart") && shown(h, "preview-7")
        });
    } else {
        wait_until(&mut h, "the first rows", |h| shown(h, "infra"));
    }
    h
}

/// Clicks the last widget labelled exactly `text`.
fn click(h: &mut H, text: &str) {
    h.get_all_by_label(text)
        .next_back()
        .expect("the widget")
        .click();
    h.run_steps(4);
}

/// Types `text` into the list filter.
fn filter(h: &mut H, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    h.get_by_label("Filter applications").type_text(text);
    h.run_steps(4);
}

/// The top of the last widget labelled exactly `text`.
fn top(h: &H, text: &str) -> f32 {
    h.get_all_by_label(text)
        .next_back()
        .expect("the row")
        .rect()
        .min
        .y
}

#[test]
fn argo_cd_and_flux_objects_share_one_list_each_with_its_tool() {
    let mut h = list();
    assert!(shown(&h, "GitOps applications"));
    for name in ["catalog", "team-apps", "infra", "ingress"] {
        assert!(shown(&h, name), "{name} is listed");
    }
    // Wave 30: the tool is a chip of its own, then the kind (the mock's `w29KindLine`), so the
    // kind words are one label and the chip another.
    assert!(shown(&h, "ApplicationSet"));
    assert!(shown(&h, "Kustomization · flux-system"));
    assert!(shown(&h, "HelmRelease · flux-system"));
    // The filter counts every object of the list and matches the kind too.
    filter(&mut h, "kustomization");
    h.get_by_label("5 of 15");
}

#[test]
fn the_old_name_still_finds_the_list() {
    let mut h = list();
    go(&mut h, "Delivery");
    go(&mut h, "Argo CD applications");
    wait_until(&mut h, "the list", |h| shown(h, "team-apps"));
}

#[test]
fn the_tiles_count_by_hand_and_a_second_click_clears() {
    let mut h = list();
    for (n, label) in [
        (15, "All"),
        (3, "Out of sync"),
        (2, "Degraded or failing"),
        (3, "Suspended"),
        (2, "Progressing"),
    ] {
        assert!(
            shown(&h, &format!("{n}\n{label}")),
            "the {label} tile counts {n}"
        );
    }
    click(&mut h, "3\nOut of sync");
    for name in ["checkout", "search", "legacy-api"] {
        assert!(shown(&h, name), "{name} is out of sync");
    }
    assert!(!shown(&h, "catalog") && !shown(&h, "infra"));
    click(&mut h, "3\nOut of sync");
    assert!(shown(&h, "catalog") && shown(&h, "infra"));
}

#[test]
fn the_health_bar_gives_unknown_and_no_value_their_own_segments() {
    // HealthSegment per object: catalog Healthy; checkout Progressing; search Degraded;
    // batch-jobs Suspended; legacy-api Missing; mystery Unknown; preview-7 unsupported; team-apps
    // and fresh no value; apps and ingress Flux ready; infra Flux failing; nightly and
    // legacy-chart Flux suspended; syncing Flux reconciling. 15 in all.
    let h = list();
    for words in [
        "Healthy 1",
        "Degraded 1",
        "Unknown 1",
        "No health value 2",
        "Flux ready 2",
        "Flux failing 1",
        "Flux suspended 2",
        "Flux reconciling 1",
    ] {
        assert!(shown(&h, words), "the legend says {words}");
    }
    assert!(shown(&h, "Unsupported: "), "preview-7's health has its own");
}

#[test]
fn a_facet_narrows_the_list_and_counts_its_values() {
    let mut h = list();
    // Tool: 8 Argo CD (7 Applications and team-apps), 7 Flux.
    assert!(shown(&h, "Argo CD (8)"));
    click(&mut h, "Flux (7)");
    assert!(shown(&h, "infra") && !shown(&h, "catalog") && !shown(&h, "team-apps"));
    // The Kind group counts within what the Tool pick lets through.
    assert!(shown(&h, "Kustomization (5)") && shown(&h, "Application (0)"));
    // With the filter, the count says how many of the list are shown: of legacy-api and
    // legacy-chart, only the Flux one passes.
    filter(&mut h, "legacy");
    h.get_by_label("1 of 15");
    assert!(!shown(&h, "legacy-api"));
    click(&mut h, "Flux (7)");
    h.get_by_label("2 of 15");
    assert!(shown(&h, "legacy-api"));
}

#[test]
fn the_list_is_most_urgent_first_and_can_sort_by_name() {
    let mut h = list();
    let order = ["infra", "legacy-api", "batch-jobs", "catalog"];
    let tops: Vec<f32> = order.iter().map(|n| top(&h, n)).collect();
    assert!(
        tops.windows(2).all(|w| w[0] < w[1]),
        "most urgent first: {order:?} at {tops:?}"
    );
    // Wave 30 (own commit): the approved mock sorts from the column headers (`w29ListApps`'s
    // `th("name","Name")`, `W29_SORT.name`), not a "Sort by name" button; same order expected.
    click(&mut h, "Name");
    let order = ["batch-jobs", "catalog", "infra", "legacy-api"];
    let tops: Vec<f32> = order.iter().map(|n| top(&h, n)).collect();
    assert!(
        tops.windows(2).all(|w| w[0] < w[1]),
        "by name: {order:?} at {tops:?}"
    );
}

#[test]
fn the_card_view_shows_the_same_objects() {
    let mut h = list();
    h.get_by_label("Name");
    click(&mut h, "Cards");
    assert!(h.query_by_label("Name").is_none(), "no table header");
    for name in ["catalog", "team-apps", "infra"] {
        assert!(shown(&h, name), "{name} has a card");
    }
}

#[test]
fn a_flux_row_opens_the_flux_pane() {
    let mut h = list();
    click(&mut h, "infra");
    wait_until(&mut h, "the pane", |h| {
        shown(h, "Kustomization in flux-system")
    });
}

#[test]
fn an_applicationset_row_opens_its_own_pane() {
    let mut h = list();
    // The ApplicationSet is settled, so it is last; the filter brings it up.
    filter(&mut h, "team");
    click(&mut h, "team-apps");
    wait_until(&mut h, "the pane", |h| shown(h, "ApplicationSet in argocd"));
    // It has no health or sync of its own (mock `w29HealthCell`).
    assert!(shown(
        &h,
        "An ApplicationSet has no health or sync of its own"
    ));
}

#[test]
fn sources_mode_lists_the_flux_source_with_its_fetch_state() {
    let mut h = list();
    click(&mut h, "Sources");
    wait_until(&mut h, "the sources", |h| shown(h, "Fetched"));
    // The tool is a chip of its own (see argo_cd_and_flux_objects...).
    assert!(shown(&h, "GitRepository · flux-system"));
    assert!(shown(
        &h,
        "main@sha1:1111111111111111111111111111111111111111"
    ));
    // Argo CD keeps repository state in its API server, not in a resource read here.
    assert!(shown(&h, "Argo CD repositories are not listed"));
}

#[test]
fn projects_mode_counts_each_projects_applications() {
    // `default`: the 7 Applications plus team-apps' template; health 1 each of Healthy,
    // Progressing, Degraded, Suspended, Missing, Unknown, and preview-7 unsupported.
    let mut h = list();
    click(&mut h, "Projects");
    wait_until(&mut h, "the projects", |h| shown(h, "everything else"));
    assert!(shown(&h, "+ 1 ApplicationSet"));
    for words in ["1 Healthy", "1 Degraded", "1 Missing"] {
        assert!(shown(&h, words), "{words}");
    }
    assert!(shown(&h, "https://kubernetes.default.svc, *"));
}

#[test]
fn in_a_short_window_no_row_is_drawn_below_the_bottom() {
    // Rule A1: a row the user cannot reach is as bad as a missing one. At 1440x900 the 15 rows do
    // not fit under the tiles, so the table scrolls inside the window instead of running past it.
    let h = list_over(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        egui::vec2(1440.0, 900.0),
    );
    let names = [
        "infra",
        "search",
        "legacy-api",
        "checkout",
        "batch-jobs",
        "legacy-chart",
        "nightly",
        "syncing",
        "fresh",
        "mystery",
        "preview-7",
        "apps",
        "catalog",
        "ingress",
        "team-apps",
    ];
    let mut drawn = 0;
    for name in names {
        for node in h.query_all_by_label(name) {
            drawn += 1;
            assert!(
                node.rect().max.y <= 900.0,
                "{name} is drawn at {:?}, below the window",
                node.rect()
            );
        }
    }
    assert!(drawn > 0, "the first rows are drawn");
}

#[test]
fn a_dropped_flux_watch_is_said_in_the_list_and_in_sources() {
    // Rule A2: rows from a watch that dropped are the last state seen, never shown as current.
    let mut h = list_over(FixtureBackend::demo_with_flux_dropped(), SIZE);
    let said = "Flux: a watch dropped; its rows are the last state seen, not live.";
    wait_until(&mut h, "the stale line", |h| shown(h, said));
    // The rows stay, marked by the line above them.
    assert!(shown(&h, "infra"));
    click(&mut h, "Sources");
    wait_until(&mut h, "the sources", |h| shown(h, "Fetched"));
    assert!(
        shown(&h, said),
        "Sources says it too: Used by counts the stale rows"
    );
}
