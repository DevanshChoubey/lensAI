//! Renders the Port forwards screen and its New forward dialog to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example forwards`. Files go to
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
use egui::accesskit::Role;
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
        .with_zone(ClockZone::Utc)
        .with_demo_forwards();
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
    h.query_all_by_label_contains(text).next().is_some()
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

fn live(dark: bool) -> Result<H> {
    let mut h = harness(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        dark,
    );
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    h.key_press(egui::Key::F);
    h.run_steps(4);
    Ok(h)
}

fn type_into(h: &mut H, label: &str, text: &str) {
    h.get_by_role_and_label(Role::TextInput, label).click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    h.run_steps(2);
}

fn main() -> Result<()> {
    let mut h = live(false)?;
    save(&mut h, "forwards-list")?;

    let mut h = live(true)?;
    save(&mut h, "forwards-list-dark")?;

    let mut h = live(false)?;
    h.get_by_label("New forward").click();
    h.run_steps(4);
    save(&mut h, "forwards-new")?;

    type_into(&mut h, "Remote port", "70000");
    type_into(&mut h, "Local port", "8080");
    h.get_by_label("Start forward").click();
    h.run_steps(4);
    save(&mut h, "forwards-invalid")?;

    // The Forward buttons of a Service's detail and of a pod's detail open the same dialog,
    // filled in for the object (Wave 5 close-out).
    let mut h = live(false)?;
    if let Some(entry) = h.get_all_by_label("Services").next() {
        entry.click();
    }
    wait_for(&mut h, "the services", |h| has(h, "checkout-api"))?;
    h.get_by_label("checkout-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(&mut h, "the detail", |h| has(h, "Close details"))?;
    h.run_steps(4);
    save(&mut h, "detail-service-forward")?;
    h.get_by_label("Forward").click();
    wait_for(&mut h, "the dialog", |h| has(h, "New port forward"))?;
    save(&mut h, "forwards-from-service")?;

    let mut h = live(false)?;
    if let Some(entry) = h.get_all_by_label("Services").next() {
        entry.click();
    }
    wait_for(&mut h, "the services", |h| has(h, "checkout-api"))?;
    h.get_by_label("checkout-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(&mut h, "the detail", |h| {
        has(h, "checkout-api-7d9f8c6b5-2xkqp")
    })?;
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    wait_for(&mut h, "the pod", |h| has(h, "Containers"))?;
    h.run_steps(4);
    save(&mut h, "detail-pod-forward")?;
    h.get_by_label("Forward").click();
    wait_for(&mut h, "the dialog", |h| has(h, "New port forward"))?;
    save(&mut h, "forwards-from-pod")?;
    Ok(())
}
