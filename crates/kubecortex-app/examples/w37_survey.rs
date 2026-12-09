//! Renders the Wave 37 screens (History, References, Problems by cause) to PNG, one file per state
//! of the mock: `cargo run -p kubecortex-app --example w37_survey`. Files go to the directory in
//! `W37_OUT` (default `target/screens/`).
//!
//! Original header of the pattern (`f7_sweep`):
//! //! directory in `W37_OUT` (default `target/screens/`): `git-hosts-not-connected.png`,
//! `git-hosts-connected.png`, `updates-off.png`, `updates-weekly.png`, `keda-resume.png` (the fixture's one `ScaledObject` is paused, so its button is Resume; the Pause dialog is covered by `app::tests_w36_f7`),
//! `secret-one-key.png`.
//!
//! Headless over `FixtureBackend` (fictional data). Nothing is sent anywhere: the connected state
//! is a setting seeded in memory (no keychain), and Weekly is seeded as just checked, so the
//! due check does not run. Rendered with `egui_kittest`'s wgpu renderer; it needs a wgpu
//! adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::applog::{AppLog, LogLevel};
use kubecortex_api::{FixtureBackend, InstallError, SearchPaths, SettingsStore, Tool, ToolboxHost};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

type H = Harness<'static, App>;

/// "Now" is the fixture's epoch, so every age the fixtures give is a real age.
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

/// A machine with kubectl and no helm, one kubeconfig whose exec auth names `example-auth`
/// (fictional), and no network: a render never reads this machine or downloads (rule E4).
struct Machine;

impl ToolboxHost for Machine {
    fn search_paths(&self) -> SearchPaths {
        SearchPaths {
            app_path: "/render/bin".to_owned(),
            system_path: String::new(),
        }
    }
    fn is_file(&self, path: &std::path::Path) -> bool {
        path == std::path::Path::new("/render/bin/kubectl")
    }
    fn version_of(&self, _tool: Tool, _path: &std::path::Path) -> Option<String> {
        Some("1.34.2".to_owned())
    }
    fn kubeconfigs(&self) -> Vec<Option<String>> {
        vec![Some(
            "apiVersion: v1\nkind: Config\nclusters:\n- name: c\n  cluster: {server: \"https://127.0.0.1:6443\"}\nusers:\n- name: u\n  user:\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      command: example-auth\ncontexts:\n- name: edge-lab\n  context: {cluster: c, user: u}\n"
                .to_owned(),
        )]
    }
    fn install_dir(&self) -> std::path::PathBuf {
        std::path::PathBuf::from("/render/bin")
    }
    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError> {
        Err(InstallError::Download(format!(
            "no network in a render: {url}"
        )))
    }
}

fn harness_over(backend: FixtureBackend, settings: Settings) -> H {
    let log = Arc::new(AppLog::new());
    let at = |s| UNIX_EPOCH + Duration::from_secs(s);
    log.record(
        at(51_600),
        LogLevel::Info,
        "kubecortex_api",
        "context staging-eu opened",
    );
    log.record(
        at(51_640),
        LogLevel::Warn,
        "kubecortex_kube",
        "watch pods staging-eu dropped; reconnecting",
    );
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            toolbox: Some(Arc::new(Machine)),
            app_log: Some(log),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w37-survey-installed");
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
    let dir = std::env::var_os("W37_OUT")
        .map_or_else(|| std::path::PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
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

fn open_deployment(h: &mut H, name: &str) -> Result<()> {
    go(h, "Deployments");
    wait_for(h, "the deployment rows", |h| has(h, name))?;
    click(h, name)?;
    wait_for(h, "the pane", |h| has(h, "History"))?;
    h.run_steps(10);
    Ok(())
}

fn open_section(h: &mut H, title: &str) -> Result<()> {
    // The pane's heading is the last button of that name (the sidebar has a "Pods" entry too).
    let Some(node) = h
        .query_all_by_role_and_label(egui::accesskit::Role::Button, title)
        .next_back()
    else {
        bail!("no {title} section");
    };
    node.click();
    h.run_steps(10);
    Ok(())
}

fn context() -> Result<H> {
    let mut h = harness_over(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        Settings::default(),
    );
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    Ok(h)
}

fn main() -> Result<()> {
    // History: recorded, reads refused, and empty; References: one missing.
    for (deployment, file, wait) in [
        ("checkout-api", "history-recorded", "Revision 4"),
        ("cart-worker", "history-denied", "Events could not be read"),
        (
            "edge-proxy",
            "history-empty",
            "not the same as nothing having happened",
        ),
    ] {
        let mut h = context()?;
        open_deployment(&mut h, deployment)?;
        // Fold Pods so the history is on screen.
        open_section(&mut h, "Pods")?;
        open_section(&mut h, "History")?;
        if wait_for(&mut h, "the history", |h| has(h, wait)).is_err() {
            println!("{file}: {wait} not found; saving what is shown");
        }
        save(&mut h, file)?;
    }
    let mut h = context()?;
    open_deployment(&mut h, "payments-gateway")?;
    wait_for(&mut h, "the references", |h| has(h, "References"))?;
    save(&mut h, "references-missing")?;
    // Problems, by cause and one row each.
    let mut h = context()?;
    go(&mut h, "Problems");
    wait_for(&mut h, "the grouped view", |h| has(h, "Checks run"))?;
    save(&mut h, "problems-by-cause")?;
    click(&mut h, "One row each")?;
    save(&mut h, "problems-one-row")
}
