//! Wave 28 through the whole app: with the cluster rail gone, every shortcut its items had still
//! works, Settings and Theme are clicked in the sidebar's foot, and there is still a click route
//! to a cluster at launch and out of Settings.
//!
//! provenance: derived: Wave 28 mock, owner approved 2026-12-06 (block "Wave 28 (2026-12-06)" in
//! `design/mock/index.html`): "Keep every keyboard shortcut the rail items had"; clusters are
//! switched with the card and C, Alt+1..9, Ctrl K and the grouped tabs. The keys are the keyboard
//! map's (`crate::keymap`): Ctrl+I the assistant, Ctrl+, Settings, Ctrl+Shift+L the theme, C the
//! switcher.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, KeyVault};

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn launch() -> H {
    let services = Services {
        vault: Some(KeyVault::memory()),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the launch screen", |h| {
        has_label(h, "Pick a context")
    });
    h
}

fn staging() -> H {
    let mut h = launch();
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h
}

fn running(h: &mut H) -> &mut Running {
    match &mut h.state_mut().mode {
        Mode::Running(running) => running,
        Mode::Unavailable(_) => panic!("the app is unavailable"),
    }
}

fn keys(h: &mut H, modifiers: egui::Modifiers, key: egui::Key) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(4);
}

/// Clicks the bar's search button and types `text` into the palette it opens.
fn search(h: &mut H, text: &str) {
    h.get_by_label("Search pods, kinds, commands").click();
    h.run_steps(3);
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(3);
}

fn dark(h: &H) -> bool {
    h.ctx.global_style().visuals.dark_mode
}

#[test]
fn the_rail_items_shortcuts_still_work() {
    let mut h = staging();
    // Ctrl+I: the assistant panel (the rail's Assistant item; it stays in the top bar).
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::I);
    assert!(running(&mut h).w7.assistant_open, "Ctrl+I opens the panel");
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::I);
    assert!(!running(&mut h).w7.assistant_open, "Ctrl+I closes it");
    // Ctrl+Shift+L: the theme (the rail's Theme item).
    let before = dark(&h);
    keys(
        &mut h,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::L,
    );
    assert_ne!(dark(&h), before, "Ctrl+Shift+L toggles the theme");
    // C: the switcher the card opens.
    keys(&mut h, egui::Modifiers::NONE, egui::Key::C);
    h.get_by_label("Switch to edge-lab");
    keys(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    // Alt+3: the third cluster (the rail's tiles).
    keys(&mut h, egui::Modifiers::ALT, egui::Key::Num3);
    wait_until(&mut h, "prod-payments open", |h| {
        has_label(h, "Cluster prod-payments, ")
    });
    // Ctrl+,: Settings (the rail's Settings item).
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::Comma);
    assert!(
        running(&mut h).w7.settings.is_some(),
        "Ctrl+, opens Settings"
    );
}

// derived: Wave 28 mock (`.nav-foot`): the foot's Settings opens Settings and its Theme toggles the
// theme, as the rail's items did.
#[test]
fn the_sidebar_foot_opens_settings_and_toggles_the_theme() {
    let mut h = staging();
    let before = dark(&h);
    h.get_by_label("Theme").click();
    h.run_steps(4);
    assert_ne!(dark(&h), before, "Theme toggles the theme");
    h.get_by_label("Settings").click();
    h.run_steps(4);
    assert!(
        running(&mut h).w7.settings.is_some(),
        "Settings opens Settings"
    );
}

// derived: Wave 28 mock: with no context open the sidebar stays dropped (Wave 19 U11, unchanged),
// so the click route to a cluster at launch is the bar's search (Ctrl K) and its "Switch to" rows.
#[test]
fn at_launch_the_search_button_reaches_a_cluster() {
    let mut h = launch();
    search(&mut h, "edge-lab");
    h.get_by_label_contains("Switch to edge-lab").click();
    wait_until(&mut h, "edge-lab open", |h| {
        has_label(h, "Cluster edge-lab, ")
    });
    assert_eq!(
        running(&mut h).current,
        Some(kubecortex_core::ContextId("edge-lab".to_owned()))
    );
}

// derived: Wave 28 mock with Wave 19 U11: Settings opened at launch drops the sidebar, and its way
// out is still a click: the search button, then a cluster.
#[test]
fn settings_opened_at_launch_has_a_click_route_out() {
    let mut h = launch();
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::Comma);
    assert!(running(&mut h).w7.settings.is_some());
    search(&mut h, "staging-eu");
    h.get_by_label_contains("Switch to staging-eu").click();
    wait_until(&mut h, "staging open", |h| {
        has_label(h, "Cluster staging-eu, ")
    });
}

// derived: Wave 28 mock: Linux and Windows always draw the buttons in the pill at the right end of
// the bar (the mock sets `wctl` to "right" whenever `wos` is not "mac"), so a saved Wave 22 "Left"
// no longer moves them: Close is still the bar's last control, at the window's top right, clear
// of the 12 px resize corner. macOS draws its own buttons, so this is not built there.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_saved_left_placement_no_longer_moves_the_buttons() {
    use kubecortex_api::SettingsStore;
    let settings = kubecortex_core::Settings {
        window_buttons: kubecortex_core::WindowButtons::Left,
        ..kubecortex_core::Settings::default()
    };
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        vault: Some(KeyVault::memory()),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the launch screen", |h| {
        has_label(h, "Pick a context")
    });
    let close = h.get_by_label("Close").rect();
    let min = h.get_by_label("Minimise").rect();
    assert!(min.right() < close.left(), "{min:?} {close:?}");
    assert!(close.top() < 46.0, "{close:?} is not in the bar");
    assert!(
        close.right() > SIZE.x - 40.0,
        "{close:?} is not at the right"
    );
    assert!(
        close.right() <= SIZE.x - 12.0,
        "{close:?} is under the corner"
    );
}

// derived: Wave 28 mock: the SRE twin link reads "6" with a red mark for the mock's staging-eu
// twin, which `TwinSeed::staging_eu` seeds: seven incidents, one of them "no action needed"
// (`IncidentState::NoActionNeeded` in the seed), and `OpenCount` counts those neither closed nor
// "no action needed", so six are open; the mock draws them red, so one is high severity. Before
// Start (every launch, Wave 8 O2) the stored incidents still count, grey (`idleTw()`).
#[test]
fn the_twin_link_counts_the_engines_open_incidents() {
    use crate::shell::chrome::TwinCount;
    use kubecortex_api::{Api, TwinSeed, fixture_epoch};
    let api = |seed: TwinSeed| {
        Api::new(
            Arc::new(FixtureBackend::demo()),
            Arc::new(TestClock::default()),
            Arc::new(|| {}),
        )
        .expect("the fixture api")
        .with_twin_seed(seed)
    };
    let running =
        TwinCount::of(&api(TwinSeed::staging_eu(fixture_epoch()).running()).twin_status());
    assert_eq!(running.open.total, 6);
    assert!(running.open.high > 0);
    assert!(running.is_bad(), "red while the twin runs");
    assert!(
        running.words().starts_with("6 open incidents, "),
        "{}",
        running.words()
    );
    let launch = TwinCount::of(&api(TwinSeed::staging_eu(fixture_epoch())).twin_status());
    assert_eq!(launch.open.total, 6, "stored incidents count before Start");
    assert!(!launch.is_bad(), "grey while the twin is not running");
}

// derived: owner, 2026-12-06, PR 56 review: at launch (no context open) the sidebar is shown. Its
// card reads "No cluster open" over "Pick one"; clicking it opens the existing switcher, whose row
// opens the cluster. The bottom row's Settings and Theme are there too.
#[test]
fn at_launch_the_sidebar_card_reaches_a_cluster() {
    let mut h = launch();
    h.get_by_label("No cluster open");
    h.get_by_label("Pick one");
    h.get_by_label("Settings");
    h.get_by_label("Theme");
    h.get_by_label("Switch context (C)").click();
    h.run_steps(3);
    h.get_by_label("Switch to edge-lab").click();
    wait_until(&mut h, "edge-lab open", |h| {
        has_label(h, "Cluster edge-lab, ")
    });
}

// derived: owner, 2026-12-06, PR 56 review: "Clicking it, or pressing C, opens the existing
// switcher" with no context open.
#[test]
fn at_launch_c_opens_the_switcher() {
    let mut h = launch();
    assert!(h.query_by_label("Switch to edge-lab").is_none());
    keys(&mut h, egui::Modifiers::NONE, egui::Key::C);
    h.get_by_label("Switch to edge-lab");
}

// derived: owner, 2026-12-06, PR 56 review: on Settings the sidebar is shown and its card names
// the open context as on any screen (staging-eu), with the bottom row.
#[test]
fn settings_keeps_the_sidebar_and_its_card_names_the_context() {
    let mut h = staging();
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::Comma);
    assert!(running(&mut h).w7.settings.is_some());
    let card = h.get_by_label("Switch context (C)").rect();
    let name = h
        .get_all_by_label("staging-eu")
        .map(|n| n.rect())
        .find(|r| card.contains_rect(*r))
        .expect("the card names staging-eu");
    assert!(card.contains_rect(name));
    // Settings' own Appearance pane has a Theme row too; the foot's sits inside the sidebar.
    assert!(
        h.get_all_by_label("Theme")
            .any(|n| card.left() <= n.rect().left() && n.rect().right() <= card.right() + 0.5),
        "the foot's Theme"
    );
    assert!(h.query_by_label("No cluster open").is_none());
}

// derived: owner, 2026-12-06, PR 56 review: Settings opened with no context open shows the
// sidebar with the "No cluster open" card, so its way out is the card.
#[test]
fn settings_at_launch_shows_the_no_cluster_card() {
    let mut h = launch();
    keys(&mut h, egui::Modifiers::COMMAND, egui::Key::Comma);
    assert!(running(&mut h).w7.settings.is_some());
    h.get_by_label("No cluster open");
    h.get_by_label("Switch context (C)").click();
    h.run_steps(3);
    h.get_by_label("Switch to staging-eu").click();
    wait_until(&mut h, "staging open", |h| {
        has_label(h, "Cluster staging-eu, ")
    });
}
