//! Renders the Custom resources screen to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example crds`. Files go to
//! `target/screens/` (`crds-groups.png`, `crds-instances.png` (Certificates),
//! `crds-forbidden-kind.png`, `crds-dark.png`).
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

fn harness(dark: bool) -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("crds-example-installed");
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

/// Opens staging-eu (Alt+2), then Custom resources from the sidebar. The sidebar scrolls, and
/// its group heading has the same name as its entry: the entry is the last one.
fn open(h: &mut H) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))?;
    if let Some(entry) = h.get_all_by_label("Custom resources").last() {
        entry.scroll_to_me();
    }
    h.run_steps(3);
    if let Some(entry) = h.get_all_by_label("Custom resources").last() {
        entry.click();
    }
    wait_for(h, "the kinds", |h| has(h, "12 kinds in 6 API groups"))
}

/// Opens a kind by its button.
fn open_kind(h: &mut H, name: &str, text: &str) -> Result<()> {
    h.get_by_role_and_label(Role::Button, name).click();
    wait_for(h, text, |h| has(h, text))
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

fn main() -> Result<()> {
    let mut h = harness(false);
    open(&mut h)?;
    save(&mut h, "crds-groups")?;
    open_kind(&mut h, "Certificate", "Live, watching 3 certificates")?;
    save(&mut h, "crds-instances")?;

    let mut h = harness(false);
    open(&mut h)?;
    open_kind(
        &mut h,
        "Constraint (forbidden)",
        "You cannot list Constraint instances here",
    )?;
    save(&mut h, "crds-forbidden-kind")?;

    let mut h = harness(true);
    open(&mut h)?;
    open_kind(&mut h, "Certificate", "Live, watching 3 certificates")?;
    save(&mut h, "crds-dark")
}
