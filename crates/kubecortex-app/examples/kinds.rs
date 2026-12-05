//! Renders the generic list and detail screens to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example kinds`. Files go to
//! `target/screens/` (`kinds-statefulsets.png`, `kinds-services.png`, `kinds-roles.png`,
//! `kinds-detail-service.png`, `kinds-detail-ingress.png`, `kinds-forbidden.png`,
//! `kinds-dark.png`).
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
use kubecortex_api::{FixtureBackend, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::Clock;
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
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("kinds-example-installed");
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
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))?;
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.scroll_to_me();
    }
    h.run_steps(3);
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
}

/// Selects `row` and opens its detail (the Enter key).
fn open_detail(h: &mut H, row: &str) -> Result<()> {
    h.get_by_label(row).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(h, "the detail", |h| has(h, "Close details"))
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

fn list(screen: &str, line: &str, name: &str, dark: bool) -> Result<()> {
    let mut h = harness(dark);
    open(&mut h, egui::Key::Num2, screen)?;
    wait_for(&mut h, line, |h| has(h, line))?;
    save(&mut h, name)
}

fn detail(screen: &str, line: &str, row: &str, text: &str, name: &str, dark: bool) -> Result<()> {
    let mut h = harness(dark);
    open(&mut h, egui::Key::Num2, screen)?;
    wait_for(&mut h, line, |h| has(h, line))?;
    open_detail(&mut h, row)?;
    wait_for(&mut h, text, |h| has(h, text))?;
    save(&mut h, name)
}

fn forbidden() -> Result<()> {
    let mut h = harness(false);
    open(&mut h, egui::Key::Num3, "Services")?;
    wait_for(&mut h, "the refusal", |h| {
        has(h, "You cannot list services here")
    })?;
    save(&mut h, "kinds-forbidden")
}

fn main() -> Result<()> {
    list(
        "StatefulSets",
        "Live, watching 2 statefulsets",
        "kinds-statefulsets",
        false,
    )?;
    list(
        "Services",
        "Live, watching 4 services",
        "kinds-services",
        false,
    )?;
    list(
        "Roles and bindings",
        "Live, watching 3 roles and bindings",
        "kinds-roles",
        false,
    )?;
    detail(
        "Services",
        "Live, watching 4 services",
        "checkout-api",
        "checkout-api-7d9f8c6b5-2xkqp",
        "kinds-detail-service",
        false,
    )?;
    detail(
        "Ingresses",
        "Live, watching 3 ingresses",
        "shop",
        "shop-tls",
        "kinds-detail-ingress",
        false,
    )?;
    forbidden()?;
    list("Services", "Live, watching 4 services", "kinds-dark", true)
}
