//! Renders the Wave 39b Certificates states to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w39b_certs`. Files go to the directory in `W39B_OUT`
//! (default `target/screens/`):
//!
//! - `gcert-read`: the Certificates view over the demo's three TLS Secrets.
//! - `gcert-more`: the same with an expired certificate, a SAN-only one and one that is not a
//!   certificate added (the mock's `bad` state, and the expired and expiring tints).
//! - `gcert-denied`: the Secret list refused.
//! - `gcert-pane`, `gcert-pane-bad`: the Certificate section of a TLS Secret's pane.
//!
//! Headless over `FixtureBackend` (fictional data). Nothing is sent anywhere. Rendered with
//! `egui_kittest`'s wgpu renderer; it needs a wgpu adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, ContextId, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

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

fn click(h: &mut H, label: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label(label).next() else {
        bail!("nothing labelled {label}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::env::var_os("W39B_OUT")
        .map_or_else(|| std::path::PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn app_over(backend: FixtureBackend) -> Result<H> {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w39b-certs-installed");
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
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    Ok(h)
}

fn secrets_certificates(backend: FixtureBackend) -> Result<H> {
    let mut h = app_over(backend)?;
    go(&mut h, "Secrets");
    wait_for(&mut h, "the toggle", |h| has(h, "Show Certificates"))?;
    click(&mut h, "Show Certificates")?;
    Ok(h)
}

fn more_secrets() -> FixtureBackend {
    let backend = FixtureBackend::demo();
    backend.script_tls_secrets(kubecortex_core::QueryResult::Value(
        kubecortex_core::Snapshot {
            value: FixtureBackend::demo_tls_secrets(),
            freshness: kubecortex_core::Freshness::Snapshot {
                at: kubecortex_api::fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        },
    ));
    backend
}

fn states() -> Result<()> {
    let mut h = secrets_certificates(FixtureBackend::demo())?;
    wait_for(&mut h, "the list", |h| has(h, "3 TLS Secrets"))?;
    save(&mut h, "gcert-read")?;
    click(&mut h, "Open payments-gateway-tls")?;
    wait_for(&mut h, "the pane", |h| has(h, "Valid until"))?;
    save(&mut h, "gcert-pane")?;

    let mut h = secrets_certificates(more_secrets())?;
    wait_for(&mut h, "the list", |h| has(h, "6 TLS Secrets"))?;
    save(&mut h, "gcert-more")?;
    click(&mut h, "Open dash-tls")?;
    wait_for(&mut h, "the pane", |h| {
        has(h, "Unsupported") && has(h, "It drops tls.key")
    })?;
    save(&mut h, "gcert-pane-bad")?;

    let backend = FixtureBackend::demo();
    backend.script_tls_secrets(kubecortex_core::QueryResult::Error(
        kubecortex_core::QueryError {
            kind: kubecortex_core::QueryErrorKind::Forbidden,
            target: kubecortex_core::Target {
                context: ContextId("staging-eu".to_owned()),
                namespace: None,
                kind: "Secret".to_owned(),
                name: None,
            },
            message: "secrets is forbidden: User cannot list resource \"secrets\"".to_owned(),
        },
    ));
    let mut h = secrets_certificates(backend)?;
    wait_for(&mut h, "the line", |h| has(h, "no access"))?;
    save(&mut h, "gcert-denied")
}

fn main() -> Result<()> {
    states()
}
