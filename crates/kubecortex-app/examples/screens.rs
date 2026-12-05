//! Renders the list screens to PNG files for comparing with `design/mock/index.html`:
//! `cargo run -p kubecortex-app --example screens`. Files go to `target/screens/`.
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
use kubecortex_core::{Clock, ContextId, ContextInfo, QueryErrorKind, ResultScope};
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

fn staging(pods: Vec<Step<kubecortex_core::PodRow>>) -> FixtureBackend {
    let info = ContextInfo {
        id: ContextId("staging-eu".to_owned()),
        cluster: "staging-eu".to_owned(),
        server: "https://staging-eu.example.com:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/staging.yaml".into(),
        is_current: true,
    };
    let scenario = Scenario {
        namespaces: vec![Step::Rows(Vec::new(), ResultScope::Complete)],
        pods,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

fn main() -> Result<()> {
    let long = Duration::from_hours(1);
    let mut h = harness(FixtureBackend::demo_dropping_after(long), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    save(&mut h, "pods-live")?;

    let mut h = harness(FixtureBackend::demo_dropping_after(long), true);
    open(&mut h, egui::Key::Num2, "Pods")?;
    wait_for(&mut h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    save(&mut h, "pods-live-dark")?;

    let mut h = harness(FixtureBackend::demo_dropping_after(long), false);
    open(&mut h, egui::Key::Num3, "Pods")?;
    wait_for(&mut h, "partial pods", |h| has(h, "Partial list"))?;
    save(&mut h, "pods-partial")?;

    let mut h = harness(FixtureBackend::demo_dropping_after(long), false);
    open(&mut h, egui::Key::Num2, "Namespaces")?;
    save(&mut h, "namespaces-live")?;

    let forbidden = Step::Failed(
        QueryErrorKind::Forbidden,
        "pods is forbidden: the user cannot list resource \"pods\" in the cluster scope".to_owned(),
    );
    let mut h = harness(staging(vec![forbidden]), false);
    open(&mut h, egui::Key::Num1, "Pods")?;
    wait_for(&mut h, "forbidden", |h| has(h, "You cannot list pods"))?;
    save(&mut h, "pods-forbidden")?;

    let empty = Step::Rows(Vec::new(), ResultScope::Complete);
    let mut h = harness(staging(vec![empty]), false);
    open(&mut h, egui::Key::Num1, "Pods")?;
    wait_for(&mut h, "empty", |h| has(h, "No pods in"))?;
    save(&mut h, "pods-empty")?;

    let mut h = harness(staging(vec![Step::Hang]), false);
    open(&mut h, egui::Key::Num1, "Pods")?;
    wait_for(&mut h, "connecting", |h| has(h, "Connecting to"))?;
    save(&mut h, "pods-connecting")?;
    Ok(())
}
