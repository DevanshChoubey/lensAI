//! Renders the Deployments screen and its confirmations to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example deployments`. Files go to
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
use kubecortex_api::Api;
use kubecortex_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::confirm::Confirmations;
use kubecortex_app::shell::ClockZone;
use kubecortex_app::theme::Theme;
use kubecortex_core::{
    Action, Clock, ContextId, ContextInfo, DeploymentRow, ObjectRef, QueryErrorKind, ResourceKind,
    ResultScope,
};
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

fn staging(deployments: Vec<Step<DeploymentRow>>) -> FixtureBackend {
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
        deployments,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

fn live(dark: bool) -> Result<H> {
    let mut h = harness(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        dark,
    );
    open(&mut h, egui::Key::Num2, "Deployments")?;
    wait_for(&mut h, "live deployments", |h| {
        has(h, "Live, watching 6 deployments")
    })?;
    Ok(h)
}

/// The confirmation alone over the demo backend: the Nodes screen is not here yet, so a drain
/// (the only action with a partial outcome) is requested directly.
struct Host {
    api: Api,
    confirm: Confirmations,
}

fn partial_drain() -> Result<()> {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let api = Api::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))?;
    let mut host = Host {
        api,
        confirm: Confirmations::new(),
    };
    let target = ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: None,
        kind: ResourceKind::Node,
        name: "ip-10-4-2-57.example.internal".to_owned(),
    };
    host.confirm.request(&host.api, Action::DrainNode, target);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, host: &mut Host| {
                let id = egui::Id::new("partial-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    host.confirm
                        .show(ui.ctx(), &Theme::light(), &host.api, fixture_epoch());
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            host,
        );
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.query_by_label("Dry run: allowed.").is_none() {
        h.step();
        if Instant::now() > deadline {
            bail!("timed out waiting for the drain plan");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.get_by_label("Drain node").click();
    while h.query_by_label_contains("partly done").is_none() {
        h.step();
        if Instant::now() > deadline {
            bail!("timed out waiting for the partial outcome");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    save_host(&mut h, "deployments-outcome-partial")
}

fn save_host(h: &mut Harness<'static, Host>, name: &str) -> Result<()> {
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
    partial_drain()?;
    let mut h = live(false)?;
    save(&mut h, "deployments-list")?;

    let mut h = live(true)?;
    save(&mut h, "deployments-list-dark")?;

    // The keyboard map with the list scopes (the hint bar sits behind the scrim).
    let mut h = live(false)?;
    h.key_press(egui::Key::Questionmark);
    h.run_steps(4);
    save(&mut h, "deployments-keymap")?;

    let mut h = live(false)?;
    h.get_by_label("ledger-sync-api").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    save(&mut h, "deployments-detail")?;

    let mut h = live(false)?;
    h.get_by_label("Restart payments-gateway").click();
    wait_for(&mut h, "the plan", |h| has(h, "Dry run: allowed."))?;
    h.run_steps(6);
    save(&mut h, "deployments-restart-confirm")?;

    let mut h = live(false)?;
    h.get_by_label("Scale payments-gateway").click();
    wait_for(&mut h, "the form", |h| has(h, "Currently 3 replicas."))?;
    h.run_steps(6);
    save(&mut h, "deployments-scale-form")?;
    h.get_by_label("Next").click();
    wait_for(&mut h, "the plan", |h| has(h, "Dry run: allowed."))?;
    h.run_steps(6);
    save(&mut h, "deployments-scale-ready")?;

    let forbidden = Step::Failed(
        QueryErrorKind::Forbidden,
        "deployments.apps is forbidden: the user cannot list resource \"deployments\"".to_owned(),
    );
    let mut h = harness(staging(vec![forbidden]), false);
    open(&mut h, egui::Key::Num1, "Deployments")?;
    wait_for(&mut h, "forbidden", |h| {
        has(h, "You cannot list deployments")
    })?;
    save(&mut h, "deployments-forbidden")?;

    let empty = Step::Rows(Vec::new(), ResultScope::Complete);
    let mut h = harness(staging(vec![empty]), false);
    open(&mut h, egui::Key::Num1, "Deployments")?;
    wait_for(&mut h, "empty", |h| has(h, "No deployments in"))?;
    save(&mut h, "deployments-empty")?;

    let mut h = harness(staging(vec![Step::Hang]), false);
    open(&mut h, egui::Key::Num1, "Deployments")?;
    wait_for(&mut h, "connecting", |h| has(h, "Connecting to"))?;
    save(&mut h, "deployments-connecting")?;
    Ok(())
}
