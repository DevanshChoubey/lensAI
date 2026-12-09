//! Wave 30 tests of the Delivery home's Rollouts parts: a rollout's pause in Recent activity,
//! and the card's numbers narrowing the Rollouts screen (the mock's `w29HomeActs` and `rfilt`,
//! `design/mock/index.html`, Wave 29, owner approved 2026-12-06).
//!
//! Derived by hand from `FixtureBackend::demo_with_rollout_pause`: `staging-eu` has two
//! rollouts in `shop`. `checkout-api` is Paused (`status.phase`) at `currentStepIndex` 1 of three
//! canary steps, so step 2 of 3, its pause begun at 2027-01-15T07:56:00Z, four minutes before the
//! fixture epoch the test clock starts at. `search-web` is Healthy and not paused. So the card
//! counts 2 rollouts and 1 paused.

use super::support::{TALL, click, click_containing, go, opened, shown, wait_for};
use kubecortex_api::FixtureBackend;

fn home() -> super::support::H {
    let mut h = opened(
        FixtureBackend::demo_with_rollout_pause(),
        TALL,
        egui::Key::Num2,
    );
    go(&mut h, "Delivery");
    wait_for(&mut h, "Needs attention");
    h
}

#[test]
fn recent_activity_lists_the_rollouts_pause() {
    let mut h = home();
    wait_for(&mut h, "Rollout checkout-api");
    assert!(shown(&h, "Paused at step 2 of 3"), "the pause, in words");
    // Changed in Wave 30: the activity age is the mock's compact form (`w29HomeActs` strips
    // " ago" from the age: `.tm`), so the pause began "4m" before the clock.
    assert!(shown(&h, "4m"), "when it began");
    assert!(!shown(&h, "4m ago"), "the compact age has no 'ago'");
}

#[test]
fn the_paused_number_opens_rollouts_narrowed_to_the_paused_one() {
    let mut h = home();
    // The numbers arrive with the rollouts read, after "Needs attention" is drawn: on a slow
    // runner (macOS CI, 2026-12-09) the click came first and found no such widget. Wait for it.
    wait_for(&mut h, "1\nPaused");
    click_containing(&mut h, "1\nPaused");
    wait_for(&mut h, "1 of 2");
    assert!(shown(&h, "checkout-api"), "the paused rollout is listed");
    assert!(!shown(&h, "search-web"), "the healthy one is not");
    click(&mut h, "Remove the Paused filter");
    wait_for(&mut h, "search-web");
    assert!(!shown(&h, "1 of 2"), "the filter is gone");
}

#[test]
fn the_rollouts_number_opens_every_rollout() {
    let mut h = home();
    wait_for(&mut h, "2\nRollouts");
    click(&mut h, "2\nRollouts");
    wait_for(&mut h, "search-web");
    assert!(shown(&h, "checkout-api"), "both rollouts are listed");
    assert!(!shown(&h, "1 of 2"), "no filter");
}

#[test]
fn the_card_title_drops_a_filter_a_number_left() {
    // Changed in Wave 30: the "Open Rollouts" button is gone and the card's title opens the
    // screen instead. Derived: the mock's card title (`w29dtool`) clears `rfilt` before opening
    // Rollouts.
    let mut h = home();
    click_containing(&mut h, "1\nPaused");
    wait_for(&mut h, "1 of 2");
    go(&mut h, "Delivery");
    wait_for(&mut h, "Needs attention");
    // The title's accessible name (the tab "Rollouts" is open here too).
    click_containing(&mut h, "Rollouts, open its list");
    wait_for(&mut h, "search-web");
    assert!(!shown(&h, "1 of 2"), "the filter is gone");
}
