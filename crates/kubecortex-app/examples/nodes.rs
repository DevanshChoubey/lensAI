//! Renders the Nodes screen and its confirmations to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example nodes`. Files go to
//! `target/screens/`.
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

const N1: &str = "ip-10-4-1-21.example.internal";
const N2: &str = "ip-10-4-2-57.example.internal";

fn live(dark: bool) -> Result<H> {
    let mut h = harness(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        dark,
    );
    open(&mut h, egui::Key::Num2, "Nodes")?;
    wait_for(&mut h, "live nodes", |h| has(h, "Live, watching 4 nodes"))?;
    wait_for(&mut h, "pod counts", |h| has(h, "5 / 58"))?;
    wait_for(&mut h, "node usage", |h| has(h, "2650m (66%)"))?;
    Ok(h)
}

fn open_detail(h: &mut H, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
}

fn main() -> Result<()> {
    let mut h = live(false)?;
    save(&mut h, "nodes-list")?;

    let mut h = live(true)?;
    save(&mut h, "nodes-list-dark")?;

    // The keyboard map with the list scopes (the hint bar sits behind the scrim).
    let mut h = live(false)?;
    h.key_press(egui::Key::Questionmark);
    h.run_steps(4);
    save(&mut h, "nodes-keymap")?;

    let mut h = live(false)?;
    open_detail(&mut h, "ip-10-4-3-08.example.internal");
    save(&mut h, "node-detail")?;

    let mut h = live(false)?;
    h.get_by_label(&format!("Cordon {N1}")).click();
    wait_for(&mut h, "the plan", |h| has(h, "Dry run: allowed."))?;
    h.run_steps(6);
    save(&mut h, "confirm-cordon")?;

    let mut h = live(false)?;
    open_detail(&mut h, N2);
    h.get_by_label("Drain").click();
    wait_for(&mut h, "the plan", |h| has(h, "Dry run: allowed."))?;
    h.run_steps(6);
    save(&mut h, "confirm-drain")?;
    h.get_by_label("Drain node").click();
    wait_for(&mut h, "the partial outcome", |h| has(h, "partly done"))?;
    h.run_steps(6);
    save(&mut h, "drain-partial")?;
    Ok(())
}
