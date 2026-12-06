//! Renders the Pods list and Settings > Appearance at every text size and row density to PNG:
//! `cargo run -p kubecortex-app --example appearance --offline`. Files go to `target/screens/`.
//!
//! Headless over `FixtureBackend` (fictional data, no cluster), rendered with `egui_kittest`'s wgpu
//! renderer; it needs a wgpu adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, KeyVault, SettingsStore};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Density, SettingValue, Settings, SystemClock, TextSize};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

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

fn harness(text_size: TextSize, density: Density) -> H {
    let settings = Settings {
        text_size,
        density,
        ..Settings::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(SystemClock),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            vault: Some(KeyVault::memory_unavailable()),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("appearance-example-installed");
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
    h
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

fn main() -> Result<()> {
    for text in <TextSize as SettingValue>::ALL {
        for density in <Density as SettingValue>::ALL {
            let name = format!("{}-{}", text.label(), density.label()).to_lowercase();
            let mut h = harness(*text, *density);
            wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
            h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
            wait_for(&mut h, "the namespaces answer", |h| {
                has(h, "Live, watching")
            })?;
            if let Some(entry) = h.get_all_by_label("Pods").next() {
                entry.click();
            }
            h.run_steps(3);
            save(&mut h, &format!("appearance-pods-{name}"))?;
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
            h.run_steps(3);
            if let Some(entry) = h.get_all_by_label("Appearance").next() {
                entry.click();
            }
            h.run_steps(3);
            save(&mut h, &format!("appearance-settings-{name}"))?;
        }
    }
    Ok(())
}
