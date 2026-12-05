//! Renders the Overview screen to PNG files for comparing with `design/mock/index.html`:
//! `cargo run -p kubecortex-app --example overview`. Files go to `target/screens/` (`overview.png`
//! for staging-eu, `overview-no-metrics.png` for prod-payments, `overview-loading.png` for a
//! cluster whose watches have not answered, and `overview-dark.png`).
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) and renders
//! with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a software one such as
//! lavapipe); no test and no gate uses it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, ContextId, ContextInfo, NamespacePhase, NamespaceRow, ResultScope};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(dark: bool) -> H {
    harness_with(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        dark,
    )
}

fn harness_with(backend: FixtureBackend, dark: bool) -> H {
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("overview-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    h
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

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens the context on Alt+`key`, then `screen` from the sidebar (which scrolls).
fn open(h: &mut H, key: egui::Key, screen: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the namespaces answer", |h| {
        has(h, "Live, watching") || has(h, "You cannot list")
    })?;
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn staging(name: &str, dark: bool) -> Result<()> {
    let mut h = harness(dark);
    open(&mut h, egui::Key::Num2, "Overview")?;
    wait_for(&mut h, "capacity", |h| has(h, "6.78 of 12 cores"))?;
    wait_for(&mut h, "kind counts", |h| has(h, "Open Services. Count 4."))?;
    save(&mut h, name)
}

fn no_metrics() -> Result<()> {
    let mut h = harness(false);
    open(&mut h, egui::Key::Num3, "Overview")?;
    wait_for(&mut h, "the notice", |h| {
        has(h, "No metrics server in this cluster")
    })?;
    save(&mut h, "overview-no-metrics")
}

/// A cluster whose nodes, pods and deployments never answer: the cards say Loading, never 0.
fn loading() -> Result<()> {
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let namespaces = vec![Step::Rows(
        vec![NamespaceRow {
            name: "web".to_owned(),
            phase: NamespacePhase::Active,
            created: fixture_epoch().checked_sub(Duration::from_hours(48)),
        }],
        ResultScope::Complete,
    )];
    let scenario = Scenario {
        namespaces,
        nodes: vec![Step::Hang],
        pods: vec![Step::Hang],
        deployments: vec![Step::Hang],
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(info, scenario)]);
    let mut h = harness_with(backend, false);
    open(&mut h, egui::Key::Num1, "Overview")?;
    wait_for(&mut h, "the loading cards", |h| has(h, "Loading"))?;
    save(&mut h, "overview-loading")
}

fn main() -> Result<()> {
    staging("overview", false)?;
    no_metrics()?;
    loading()?;
    staging("overview-dark", true)
}
