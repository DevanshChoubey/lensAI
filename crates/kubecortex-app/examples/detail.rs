//! Renders the pod detail screen to PNG files for comparing with `design/mock/index.html`:
//! `cargo run -p kubecortex-app --example detail`. Files go to `target/screens/`.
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

fn harness(backend: FixtureBackend, dark: bool) -> H {
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("screens-example-installed");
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
    h.query_by_label_contains(text).is_some()
}

/// Opens the context on Alt+`key`, then `screen` from the sidebar.
fn open(h: &mut H, key: egui::Key, screen: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the namespaces answer", |h| {
        has(h, "Live, watching") || has(h, "Signed out.")
    })?;
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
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

/// Opens the pod's detail from the Pods screen (select, then Enter).
fn open_detail(h: &mut H, name: &str) -> Result<()> {
    h.get_by_label(name).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(h, "the detail", |h| has(h, "Collapse"))
}

fn tab(h: &mut H, name: &str) {
    h.get_by_label(&format!("{name} tab")).click();
    h.run_steps(2);
}

fn main() -> Result<()> {
    const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
    let long = Duration::from_hours(1);
    let new = |dark| harness(FixtureBackend::demo_dropping_after(long), dark);

    let mut h = new(false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    open_detail(&mut h, GATEWAY)?;
    wait_for(&mut h, "the pod read", |h| has(h, "0/1 ready, 17"))?;
    save(&mut h, "detail-overview")?;
    tab(&mut h, "YAML");
    wait_for(&mut h, "the YAML", |h| has(h, "apiVersion"))?;
    save(&mut h, "detail-yaml")?;
    tab(&mut h, "Events");
    save(&mut h, "detail-events")?;
    tab(&mut h, "Overview");
    h.get_by_label("Delete").click();
    wait_for(&mut h, "the dialog", |h| has(h, "Delete pod?"))?;
    save(&mut h, "detail-delete")?;

    let mut h = new(true);
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    open_detail(&mut h, GATEWAY)?;
    wait_for(&mut h, "the pod read", |h| has(h, "0/1 ready, 17"))?;
    save(&mut h, "detail-overview-dark")?;

    // kind-dev's fixture has no detail: every read says what it cannot do.
    let mut h = new(false);
    open(&mut h, egui::Key::Num1, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "hello-web-5d8f7b6c9-4vq2k"))?;
    open_detail(&mut h, "hello-web-5d8f7b6c9-4vq2k")?;
    h.run_steps(20);
    save(&mut h, "detail-unsupported")?;
    Ok(())
}
