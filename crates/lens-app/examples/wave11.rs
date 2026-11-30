//! Renders the Wave 10 and 11 operator screens (Delivery, Scaling, Secret sync) to PNG files:
//! `cargo run -p lens-app --example wave11 [dark]`. Files go to `target/screens/`.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) and renders
//! with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a software one such as
//! lavapipe); no test and no gate uses it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use lens_api::{FixtureBackend, fixture_epoch};
use lens_app::app::App;
use lens_app::shell::ClockZone;
use lens_core::Clock;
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
                    lens_app::theme::install(ui.ctx());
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
    go(h, screen);
    Ok(())
}

/// Opens the screen `screen` through the Go to palette (the sidebar is taller than the window).
fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Clicks the first widget labelled `text`, then lets the reads answer.
fn click(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label(text).next() else {
        bail!("nothing labelled {text}");
    };
    node.click();
    settle(h);
    Ok(())
}

/// Clicks the last widget labelled `text` (a list row under an attention panel).
fn pick(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h.query_all_by_label(text).last() else {
        bail!("nothing labelled {text}");
    };
    node.click();
    settle(h);
    Ok(())
}

/// Clicks the last widget whose label ends with `text` (a pane's button, drawn after the list).
fn press(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h
        .query_all_by_label_contains(text)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(text))
        })
        .last()
    else {
        bail!("no button {text}");
    };
    node.click();
    settle(h);
    Ok(())
}

fn settle(h: &mut H) {
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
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
    let dark = std::env::args().any(|a| a == "dark");
    let tag = if dark { "-dark" } else { "" };
    let long = Duration::from_hours(1);
    let mut h = harness(FixtureBackend::demo_dropping_after(long), dark);
    open(&mut h, egui::Key::Num2, "Delivery")?;
    wait_for(&mut h, "the presence read", |h| has(h, "Needs attention"))?;
    settle(&mut h);
    save(&mut h, &format!("w11-dv-home{tag}"))?;
    go(&mut h, "Argo CD applications");
    wait_for(&mut h, "the applications", |h| has(h, "checkout"))?;
    settle(&mut h);
    save(&mut h, &format!("w11-dv-argo{tag}"))?;
    click(&mut h, "checkout")?;
    save(&mut h, &format!("w11-dv-argo-pane{tag}"))?;
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    save(&mut h, &format!("w11-dv-argo-exp{tag}"))?;
    press(&mut h, " Sync")?;
    save(&mut h, &format!("w11-dv-sync{tag}"))?;
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    go(&mut h, "Flux resources");
    wait_for(&mut h, "the Flux resources", |h| has(h, "infra"))?;
    settle(&mut h);
    save(&mut h, &format!("w11-dv-flux{tag}"))?;
    click(&mut h, "nightly")?;
    save(&mut h, &format!("w11-dv-flux-susp{tag}"))?;
    go(&mut h, "Rollouts");
    wait_for(&mut h, "the rollouts", |h| has(h, "checkout-api"))?;
    settle(&mut h);
    save(&mut h, &format!("w11-dv-rollout{tag}"))?;
    click(&mut h, "checkout-api")?;
    save(&mut h, &format!("w11-dv-rollout-pane{tag}"))?;
    press(&mut h, " Promote")?;
    save(&mut h, &format!("w11-dv-promote{tag}"))?;
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    let steps: [(&str, &str, &str, Option<&str>); 5] = [
        ("sc", "Scaling", "orders-worker", Some(" Pin replicas")),
        ("sc-keda", "KEDA scalers", "orders-worker", Some(" Resume")),
        ("sc-vpa", "Vertical recommendations", "fraud-score", None),
        ("sc-karp", "Karpenter", "general", None),
        ("es", "Secret sync", "db-creds", Some(" Force refresh")),
    ];
    for (name, screen, row, action) in steps {
        go(&mut h, screen);
        settle(&mut h);
        settle(&mut h);
        save(&mut h, &format!("w11-{name}-list{tag}"))?;
        if pick(&mut h, row).is_err() {
            continue;
        }
        settle(&mut h);
        save(&mut h, &format!("w11-{name}-pane{tag}"))?;
        if let Some(action) = action {
            if press(&mut h, action).is_ok() {
                settle(&mut h);
                save(&mut h, &format!("w11-{name}-confirm{tag}"))?;
                h.key_press(egui::Key::Escape);
                settle(&mut h);
            }
        }
        h.key_press(egui::Key::Escape);
        settle(&mut h);
    }
    let mut k = harness(FixtureBackend::demo_dropping_after(long), dark);
    open(&mut k, egui::Key::Num1, "Rollouts")?;
    settle(&mut k);
    settle(&mut k);
    save(&mut k, &format!("w11-dv-rollout-notinst{tag}"))?;
    go(&mut k, "Secret sync");
    settle(&mut k);
    settle(&mut k);
    save(&mut k, &format!("w11-es-notinst{tag}"))?;
    Ok(())
}
