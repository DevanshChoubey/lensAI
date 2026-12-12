//! Renders the Wave 40 Insights states to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w40_insights`. Files go to the directory in `W40_OUT`
//! (default `target/screens/`):
//!
//! - `vulns`, `vulns-pane` (cart-worker), `vulns-notinst`, `vulns-stale`, `vulns-noreport`
//!   (metrics-relay opened);
//! - `cost`, `cost-wl-pane` (30 days by workload, fraud-score), `cost-notinst`,
//!   `cost-forbidden`, `cost-nodata`, `cost-unsupported`;
//! - `settings-cost-unchecked`, `settings-cost-reachable`, `settings-cost-forbidden`.
//!
//! Headless over `FixtureBackend` (fictional data). Nothing is sent anywhere. Rendered with
//! `egui_kittest`'s wgpu renderer; it needs a wgpu adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{
    Harness,
    kittest::{NodeT as _, Queryable},
};
use kubecortex_api::{CostScenario, FixtureBackend, SettingsStore, VulnScenario};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn wait_for(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("timed out waiting for {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(h: &mut H, label: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label(label).next() else {
        bail!("nothing labelled {label}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::env::var_os("W40_OUT")
        .map_or_else(|| std::path::PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn app_over(backend: FixtureBackend) -> Result<H> {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w40-insights-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(egui::Theme::Light);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    Ok(h)
}

fn screen(backend: FixtureBackend, name: &str, ready: &str) -> Result<H> {
    let mut h = app_over(backend)?;
    go(&mut h, name);
    wait_for(&mut h, ready, |h| has(h, ready))?;
    Ok(h)
}

fn vulns(scenario: VulnScenario) -> FixtureBackend {
    let backend = FixtureBackend::demo();
    backend.script_vulnerabilities(scenario);
    backend
}

fn cost(scenario: CostScenario) -> FixtureBackend {
    let backend = FixtureBackend::demo();
    backend.script_cost(scenario);
    backend
}

fn settled(h: &mut H, label: &str) -> Result<()> {
    let last = std::cell::Cell::new(None);
    wait_for(h, label, |h| {
        let at = h
            .query_all_by_label(label)
            .next()
            .and_then(|n| n.accesskit_node().raw_bounds());
        let ok = at.is_some() && at == last.get();
        last.set(at);
        ok
    })?;
    click(h, label)
}

fn vulnerabilities() -> Result<()> {
    let mut h = screen(
        FixtureBackend::demo(),
        "Vulnerabilities",
        "Open cart-worker:2.3.1",
    )?;
    save(&mut h, "vulns")?;
    settled(&mut h, "Open cart-worker:2.3.1")?;
    wait_for(&mut h, "the findings", |h| has(h, "Critical and High ("))?;
    save(&mut h, "vulns-pane")?;
    let mut h = screen(
        vulns(VulnScenario::NotInstalled),
        "Vulnerabilities",
        "Not installed",
    )?;
    save(&mut h, "vulns-notinst")?;
    let mut h = screen(
        vulns(VulnScenario::Stale),
        "Vulnerabilities",
        "older than 24 h",
    )?;
    save(&mut h, "vulns-stale")?;
    let mut h = screen(
        vulns(VulnScenario::NoReport),
        "Vulnerabilities",
        "Open metrics-relay:0.8.4",
    )?;
    settled(&mut h, "Open metrics-relay:0.8.4")?;
    wait_for(&mut h, "the pane", |h| has(h, "has no VulnerabilityReport"))?;
    save(&mut h, "vulns-noreport")
}

fn costs() -> Result<()> {
    let mut h = screen(FixtureBackend::demo(), "Cost", "Open checkout")?;
    save(&mut h, "cost")?;
    click(&mut h, "30 days")?;
    click(&mut h, "By workload")?;
    wait_for(&mut h, "the workloads", |h| has(h, "Open fraud-score"))?;
    settled(&mut h, "Open fraud-score")?;
    wait_for(&mut h, "the pane", |h| {
        has(h, "Requests compared with usage")
    })?;
    save(&mut h, "cost-wl-pane")?;
    let mut h = screen(cost(CostScenario::NotInstalled), "Cost", "Not installed")?;
    save(&mut h, "cost-notinst")?;
    let mut h = screen(cost(CostScenario::Forbidden), "Cost", "No permission")?;
    save(&mut h, "cost-forbidden")?;
    let mut h = screen(cost(CostScenario::NoData), "Cost", "No data yet")?;
    save(&mut h, "cost-nodata")?;
    let mut h = screen(cost(CostScenario::NotFinite), "Cost", "Unsupported")?;
    save(&mut h, "cost-unsupported")
}

fn settings(backend: FixtureBackend, name: &str, checked: bool) -> Result<()> {
    let mut h = app_over(backend)?;
    if checked {
        go(&mut h, "Cost");
        wait_for(&mut h, "the cost screen", |h| {
            has(h, "OpenCost") || has(h, "No permission")
        })?;
    }
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(4);
    let Some(entry) = h.query_all_by_label("This context").next() else {
        bail!("the Settings pane list has no This context entry");
    };
    entry.click();
    h.run_steps(4);
    // The page starts on the first context listed; pick staging-eu as a user would.
    if let Some(combo) = h.query_all_by_label_contains("Context: ").next() {
        combo.click();
    }
    h.run_steps(3);
    if let Some(option) = h.query_all_by_label("staging-eu").last() {
        option.click();
    }
    h.run_steps(4);
    wait_for(&mut h, "the cost row", |h| has(h, "Cost source"))?;
    save(&mut h, name)
}

fn main() -> Result<()> {
    vulnerabilities()?;
    costs()?;
    settings(FixtureBackend::demo(), "settings-cost-unchecked", false)?;
    settings(FixtureBackend::demo(), "settings-cost-reachable", true)?;
    settings(
        cost(CostScenario::Forbidden),
        "settings-cost-forbidden",
        true,
    )
}
