//! provenance: derived from the Wave 29 mock (`design/mock/index.html`, "Delivery home (Wave 29)", owner approved 2026-12-06; the "Wave 29 (2026-12-06)" block). Expected numbers are worked out by hand from the demo fixture (`kubecortex-api/src/fixture_backend/delivery.rs` and `delivery_data.rs`), never copied from a run of the code.
//!
//! Through the whole app: one card per tool with clickable counts, the Needs attention list, the
//! Flux sources strip, and the states of a tool that is not installed or refused.
//!
//! `staging-eu` (Alt+2): Argo CD Applications `catalog` Healthy/Synced, `checkout`
//! Progressing/OutOfSync (last operation Succeeded), `search` Degraded/OutOfSync, `batch-jobs`
//! Suspended/Synced, `legacy-api` Missing/OutOfSync, `mystery` Unknown/Unknown, `preview-7`
//! Hibernating (an unknown health). So 7 Applications, 3 out of sync, 1 degraded, 0 sync failed.
//! Flux: Kustomizations `apps` Ready, `infra` Ready False, `nightly` suspended, `fresh` with no
//! Ready condition, `syncing` Unknown; `HelmReleases` `ingress` Ready, `legacy-chart` suspended. So 7
//! objects, 1 failing (`infra`), 2 suspended. Every Flux source kind is scripted (Wave 30:
//! `storefront` `GitRepository`, Ready False; `metrics` `HelmRepository` and `ledger-charts`
//! `OCIRepository`, both Ready True). Rollouts: one, `checkout-api`.
//! `kind-dev` (Alt+1): Argo Rollouts not installed; Argo CD and Flux installed with no script.
//! `prod-payments` (Alt+3): Argo CD listing forbidden.

use super::tests::{TestClock, harness_over, wait_until};
use super::*;
use crate::shell::NavItem;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn app(key: egui::Key) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
            3600,
        ))),
        clock,
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        super::tests::has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_until(&mut h, "the context", |h| {
        super::tests::has_label(h, "Live, watching")
    });
    h
}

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

/// A count on a card: its number over its words (`n` then a line break then `label`).
fn count_shown(h: &H, n: u32, label: &str) -> bool {
    h.query_all_by_label_contains(&format!("{n}\n{label}"))
        .next()
        .is_some()
}

/// Waits for the Delivery home and for every listing it reads to answer. The heading draws
/// before the listings do, and a listing still on its way shows "Reading … for this context."
/// (`screens/ops/delivery.rs`, `Gap::Waiting`), never a count, so reading the cards before that
/// line is gone races the data on a slow runner.
fn wait_for_home(h: &mut H) {
    wait_until(h, "the home", |h| shown(h, "Needs attention"));
    wait_until(h, "every listing the home reads", |h| {
        !h.query_all_by_label_contains(" for this context.")
            .any(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with("Reading "))
            })
    });
}

/// Clicks the count `n` `label`.
fn click_count(h: &mut H, n: u32, label: &str) {
    wait_until(h, "the count", |h| count_shown(h, n, label));
    h.query_all_by_label_contains(&format!("{n}\n{label}"))
        .next()
        .expect("the count")
        .click();
    h.run_steps(4);
}

#[test]
fn the_cards_show_the_counts_worked_out_by_hand() {
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    // Wait for what is read below: each card's first count (a card still on its way draws
    // nothing to count yet, so an absence of "Reading" lines alone can pass too early).
    wait_until(&mut h, "the cards", |h| {
        count_shown(h, 7, "Applications")
            && count_shown(h, 7, "Objects")
            && count_shown(h, 1, "Rollouts")
    });
    // Argo CD: 7 Applications, 3 out of sync, 1 degraded, no failed sync.
    assert!(count_shown(&h, 7, "Applications"));
    assert!(count_shown(&h, 3, "Out of sync"));
    assert!(count_shown(&h, 1, "Degraded"));
    assert!(count_shown(&h, 0, "Sync failed"));
    // Flux: 7 objects, 1 failing, 2 suspended.
    assert!(count_shown(&h, 7, "Objects"));
    assert!(count_shown(&h, 1, "Failing"));
    assert!(count_shown(&h, 2, "Suspended"));
    // Rollouts: one, `checkout-api`, waiting at its pause step (status.phase Paused, a
    // CanaryPauseStep condition, spec.paused false): the mock counts it as paused.
    assert!(count_shown(&h, 1, "Rollouts"));
    assert!(count_shown(&h, 1, "Paused"));
}

#[test]
fn a_count_click_opens_the_gitops_list_or_the_rollouts() {
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    click_count(&mut h, 3, "Out of sync");
    assert_eq!(h.state().current_nav(), Some(NavItem::ArgoApps));
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    click_count(&mut h, 1, "Rollouts");
    assert_eq!(h.state().current_nav(), Some(NavItem::Rollouts));
}

#[test]
fn needs_attention_lists_the_flagged_rows_worst_first() {
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    wait_until(&mut h, "the attention lines", |h| {
        shown(h, "Out of sync with Git")
    });
    // Four lines in all: infra (Apply failed), search (Degraded), legacy-api (Missing) and
    // checkout (out of sync). Nothing else is flagged: the rest are settled, suspended or unknown.
    assert!(shown(&h, "Apply failed"));
    assert!(shown(&h, "Health is Degraded"));
    assert!(shown(&h, "Health is Missing"));
    assert!(shown(&h, "Out of sync with Git"));
    assert!(!shown(&h, "+1 more"), "four lines fit under the cap");
}

#[test]
fn an_attention_object_opens_its_side_pane() {
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    // The panel's heading is drawn before its rows have arrived, so wait for the link itself.
    wait_until(&mut h, "the object link", |h| {
        h.query_all_by_label("Application search").next().is_some()
    });
    h.query_all_by_label("Application search")
        .next()
        .expect("the object link")
        .click();
    h.run_steps(4);
    assert_eq!(h.state().current_nav(), Some(NavItem::ArgoApps));
    wait_until(&mut h, "the pane", |h| shown(h, "Application in"));
}

#[test]
fn the_flux_sources_strip_shows_every_kind_and_counts_the_failing_source() {
    // Changed in Wave 30 (Delivery home, the mock's `w29dsrc`): the staging fixture now scripts
    // all three source kinds, so every kind is read and the strip is complete. Derived from
    // `delivery_data.rs` (`more_objects`): GitRepository `flux-system` (Ready True) and
    // `storefront` (Ready False), HelmRepository `metrics` (Ready True), OCIRepository
    // `ledger-charts` (Ready True). One source fails, so the Flux card counts "1 Sources failing".
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    wait_until(&mut h, "the sources strip", |h| {
        shown(h, "flux-system") && count_shown(h, 1, "Sources failing")
    });
    assert!(shown(&h, "flux-system"));
    assert!(shown(&h, "storefront"));
    assert!(shown(&h, "metrics"));
    assert!(shown(&h, "ledger-charts"));
    assert!(shown(&h, "Fetch failing"));
    assert!(count_shown(&h, 1, "Sources failing"));
    assert!(
        !shown(&h, "Not read for this context"),
        "every source kind was read"
    );
}

#[test]
fn a_tool_not_installed_shows_one_line_and_check_again_not_zeros() {
    let mut h = app(egui::Key::Num1);
    go(&mut h, "Delivery");
    wait_until(&mut h, "the rollouts state", |h| {
        shown(h, "Not installed in kind-dev")
    });
    assert!(shown(&h, "Check again"));
    assert!(
        !count_shown(&h, 0, "Rollouts"),
        "no zero count for a missing tool"
    );
    assert!(!count_shown(&h, 0, "Paused"));
    assert!(!count_shown(&h, 0, "Analysis failing"));
}

#[test]
fn a_refused_tool_shows_the_refusal_line_and_no_count() {
    let mut h = app(egui::Key::Num3);
    go(&mut h, "Delivery");
    wait_until(&mut h, "the refusal", |h| {
        shown(h, "No permission to list Argo CD, so no count is shown")
    });
    assert!(shown(&h, "Check again"));
    assert!(
        !count_shown(&h, 0, "Applications"),
        "no zero count for a refused tool"
    );
    assert!(!count_shown(&h, 0, "Out of sync"));
}

#[test]
fn the_cards_drop_the_found_chip_the_open_buttons_and_the_top_line() {
    // Wave 30 (the reviewer's list, mock `w29HomeCard`): the title and the numbers navigate, so
    // there is no "Open" button and no "Found" chip, and no line about the CRDs above the cards.
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    assert!(!shown(&h, "Found"), "no Found chip");
    assert!(!shown(&h, "Open Argo CD"));
    assert!(!shown(&h, "Open Flux"));
    assert!(!shown(&h, "Open Rollouts"));
    assert!(!shown(&h, "found from the CRDs"), "no line above the cards");
}

#[test]
fn the_flux_sources_show_times_not_revisions_and_the_activity_offers_view_all() {
    // A raw revision such as `main@sha1:1111...` is not read on this screen: a source shows its
    // kind and its last change in words. Recent activity ends in "View all" (the mock's `w29dall`).
    let mut h = app(egui::Key::Num2);
    go(&mut h, "Delivery");
    wait_for_home(&mut h);
    wait_until(&mut h, "the sources and the activity", |h| {
        shown(h, "GitRepository") && shown(h, "View all")
    });
    assert!(!shown(&h, "sha1"), "no raw revision text");
    assert!(shown(&h, "GitRepository"), "the kind, in words");
    assert!(shown(&h, "View all"));
}
