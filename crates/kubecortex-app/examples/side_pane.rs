//! Renders the object side pane (closed, open, expanded, narrow; light and dark) to PNG files for
//! comparing with `design/mock/index.html`: `cargo run -p kubecortex-app --example side_pane`. Files go
//! to `target/screens/`.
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

fn state(h: &mut H, dark: bool, suffix: &str) -> Result<()> {
    const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
    let sfx = if dark { "-dark" } else { "" };
    open(h, egui::Key::Num2, "Pods")?;
    wait_for(h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    save(h, &format!("pane-pods-closed{sfx}{suffix}"))?;
    h.get_by_label(GATEWAY).click();
    wait_for(h, "the pane", |h| has(h, "0/1 ready, 17"))?;
    save(h, &format!("pane-pods-open{sfx}{suffix}"))?;
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    save(h, &format!("pane-pods-expanded{sfx}{suffix}"))?;
    Ok(())
}

/// Drags the handle labelled `label` to `x`.
fn drag_to(h: &mut H, label: &str, x: f32) {
    let grip = h.get_by_label(label).rect().center();
    h.hover_at(grip);
    h.drag_at(grip);
    h.event(egui::Event::PointerMoved(egui::pos2(x, grip.y)));
    h.run_steps(2);
    h.drop_at(egui::pos2(x, grip.y));
    h.run_steps(3);
}

/// Pods checkboxes and Columns, the pane and the Assistant dragged to 80 %, Helm through the pane.
fn extras(dark: bool) -> Result<()> {
    const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
    const OTHER: &str = "payments-gateway-66b4d7c8f-x2v9p";
    let sfx = if dark { "-dark" } else { "" };
    let long = Duration::from_hours(1);
    let mut h = harness(FixtureBackend::demo_dropping_after(long), dark);
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    h.get_by_label(&format!("Select {GATEWAY}")).click();
    h.get_by_label(&format!("Select {OTHER}")).click();
    save(&mut h, &format!("pane-pods-checked{sfx}"))?;
    h.get_by_label("Columns").click();
    save(&mut h, &format!("pane-pods-cols{sfx}"))?;
    h.get_by_label("Columns").click();
    h.run_steps(2);
    h.get_by_label(GATEWAY).click();
    wait_for(&mut h, "the pane", |h| has(h, "0/1 ready, 17"))?;
    drag_to(&mut h, "Resize the pane", 200.0);
    save(&mut h, &format!("pane-pods-wide{sfx}"))?;
    h.key_press(egui::Key::Escape);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::I);
    wait_for(&mut h, "the assistant", |h| has(h, "Resize the panel"))?;
    h.run_steps(3);
    save(&mut h, &format!("pane-assistant{sfx}"))?;
    drag_to(&mut h, "Resize the panel", 200.0);
    save(&mut h, &format!("pane-assistant-wide{sfx}"))?;
    let mut h = harness(FixtureBackend::demo_dropping_after(long), dark);
    open(&mut h, egui::Key::Num2, "Helm releases")?;
    h.run_steps(8);
    save(&mut h, &format!("pane-helm-closed{sfx}"))?;
    if let Some(row) = h.query_all_by_label_contains("edge-proxy").next() {
        row.click();
    }
    h.run_steps(8);
    save(&mut h, &format!("pane-helm-open{sfx}"))?;
    Ok(())
}

fn main() -> Result<()> {
    let long = Duration::from_hours(1);
    let new = |dark| harness(FixtureBackend::demo_dropping_after(long), dark);
    for dark in [false, true] {
        let mut h = new(dark);
        state(&mut h, dark, "")?;
        extras(dark)?;
    }
    // Narrow: the pane takes the whole width and the list is behind it.
    let mut h = new(false);
    h.set_size(egui::vec2(900.0, 900.0));
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    h.get_by_label("payments-gateway-66b4d7c8f-lm5sd").click();
    wait_for(&mut h, "the pane", |h| has(h, "0/1 ready, 17"))?;
    save(&mut h, "pane-pods-narrow")?;
    // The same container on Deployments.
    let mut h = new(false);
    open(&mut h, egui::Key::Num2, "Deployments")?;
    wait_for(&mut h, "deployments", |h| {
        has(h, "Live, watching 6 deployments")
    })?;
    h.get_by_label("cart-worker").click();
    h.run_steps(4);
    save(&mut h, "pane-deployments-open")?;
    Ok(())
}
