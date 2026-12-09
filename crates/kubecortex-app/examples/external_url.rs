//! Renders Settings > Context > Metrics source > External URL to PNG, one file per state of the
//! mock (`#screen=settings&setPane=context&promext=set&extauth=...&exttest=...`):
//! `cargo run -p kubecortex-app --example external_url --offline`. Files go to `target/screens/`
//! (or the directory in `EXTERNAL_URL_OUT`).
//!
//! Headless over `FixtureBackend` (fictional data; the Test answers are scripted, nothing is
//! sent anywhere), rendered with `egui_kittest`'s wgpu renderer; it needs a wgpu adapter. No test
//! and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, KeyVault, SettingsStore};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Exporter, ExternalFailure, ExternalTest, Settings, SystemClock};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

use egui::accesskit::Role;

/// One typed field: a visible one, or one drawn as dots.
enum Typed {
    Plain(&'static str),
    Secret(&'static str),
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

fn harness(backend: &FixtureBackend) -> H {
    let app = App::with_services(
        Arc::new(backend.clone()),
        Arc::new(SystemClock),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
            vault: Some(KeyVault::memory_unavailable()),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1500.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("external-url-example-installed");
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
    let dir = std::env::var_os("EXTERNAL_URL_OUT")
        .map_or_else(|| std::path::PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn click(h: &mut H, label: &str) {
    if let Some(node) = h.get_all_by_label(label).next() {
        node.click();
    }
    h.run_steps(3);
}

fn type_into(h: &mut H, role: egui::accesskit::Role, index: usize, text: &str) {
    if let Some(node) = h.get_all_by_role(role).nth(index) {
        node.click();
        node.type_text(text);
    }
    h.run_steps(2);
}

/// One state: the auth picked, the Test answer scripted and the pane drawn after pressing Test.
fn state(
    name: &str,
    auth: &str,
    typed: &[Typed],
    keys: bool,
    result: Option<ExternalTest>,
    chip: &str,
) -> Result<()> {
    let backend = FixtureBackend::demo();
    backend.script_external_test(result);
    let mut h = harness(&backend);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    click(&mut h, "This context");
    click(&mut h, "External URL");
    let url = if auth == "AWS SigV4" {
        "https://prom-eu.example.com/workspaces/ws-01/"
    } else {
        "https://metrics.example.com/prometheus"
    };
    type_into(&mut h, Role::TextInput, 0, url);
    click(&mut h, auth);
    if keys {
        click(&mut h, "Access keys");
    }
    let (mut plain, mut secret) = (1, 0);
    for entry in typed {
        match entry {
            Typed::Plain(text) => {
                type_into(&mut h, Role::TextInput, plain, text);
                plain += 1;
            }
            Typed::Secret(text) => {
                type_into(&mut h, Role::PasswordInput, secret, text);
                secret += 1;
            }
        }
    }
    if chip != "Not tested" {
        click(&mut h, "Test");
        wait_for(&mut h, "the test answer", |h| has(h, chip))?;
    }
    save(&mut h, name)
}

fn main() -> Result<()> {
    let reachable = ExternalTest::Reachable {
        version: Some("2.53.1".to_owned()),
        path: "/api/v1/status/buildinfo".to_owned(),
        elapsed_ms: 180,
        missing: Vec::<Exporter>::new(),
    };
    state(
        "external-sigv4-reachable",
        "AWS SigV4",
        &[Typed::Plain("eu-west-1"), Typed::Plain("metrics-reader")],
        false,
        Some(reachable.clone()),
        "Signed request accepted",
    )?;
    state(
        "external-bearer-refused",
        "Bearer token",
        &[Typed::Secret("example-token-value")],
        false,
        Some(ExternalTest::Failed(ExternalFailure::Refused {
            status: 401,
        })),
        "The credentials were refused",
    )?;
    state(
        "external-none-cannot-connect",
        "None",
        &[],
        false,
        Some(ExternalTest::Failed(ExternalFailure::CannotConnect {
            detail: "connect: connection timed out after 10 s".to_owned(),
        })),
        "No answer from the address",
    )?;
    state(
        "external-basic-not-prometheus",
        "Basic",
        &[
            Typed::Plain("metrics-reader"),
            Typed::Secret("example-password"),
        ],
        false,
        Some(ExternalTest::Failed(ExternalFailure::NotPrometheus {
            path: "/api/v1/status/buildinfo".to_owned(),
            detail: "answered HTTP 404: an HTML page".to_owned(),
        })),
        "Something answered, but it is not Prometheus",
    )?;
    state(
        "external-none-offline",
        "None",
        &[],
        false,
        Some(ExternalTest::Failed(ExternalFailure::Offline)),
        "Not tested: the Offline switch is on",
    )?;
    state(
        "external-sigv4-keys-not-tested",
        "AWS SigV4",
        &[
            Typed::Plain("eu-west-1"),
            Typed::Plain("EXAMPLEKEYID000000"),
            Typed::Secret("example-secret"),
        ],
        true,
        None,
        "Not tested",
    )
}
