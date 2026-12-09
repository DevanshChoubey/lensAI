//! Renders the Wave 36 F7 screens to PNG, one file per state of the mock, for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example f7_sweep`. Files go to the
//! directory in `F7_OUT` (default `target/screens/`): `git-hosts-not-connected.png`,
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
use egui_kittest::{
    Harness,
    kittest::{NodeT as _, Queryable},
};
use kubecortex_api::applog::{AppLog, LogLevel};
use kubecortex_api::{FixtureBackend, InstallError, SearchPaths, SettingsStore, Tool, ToolboxHost};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{GitHostLink, Settings, SystemClock, UpdateCheck};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn harness(settings: Settings) -> H {
    harness_over(FixtureBackend::demo(), settings)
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
        Arc::new(SystemClock),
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
                let id = egui::Id::new("f7-sweep-installed");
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
    let dir = std::env::var_os("F7_OUT")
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

fn settings_pane(settings: Settings, pane: &str) -> Result<H> {
    let mut h = harness(settings);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    click(&mut h, pane)?;
    Ok(h)
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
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

fn main() -> Result<()> {
    let mut h = settings_pane(Settings::default(), "Git hosts")?;
    save(&mut h, "git-hosts-not-connected")?;
    let connected = Settings {
        git_host: Some(GitHostLink {
            login: "example-user".to_owned(),
            connected_at: 1_765_290_240,
        }),
        ..Settings::default()
    };
    let mut h = settings_pane(connected, "Git hosts")?;
    save(&mut h, "git-hosts-connected")?;
    let mut h = settings_pane(Settings::default(), "Updates")?;
    save(&mut h, "updates-off")?;
    let weekly = Settings {
        update_check: UpdateCheck::Weekly,
        update_last_checked: Some(now_seconds()),
        ..Settings::default()
    };
    let mut h = settings_pane(weekly, "Updates")?;
    save(&mut h, "updates-weekly")?;
    let mut h = settings_pane(Settings::default(), "Security")?;
    save(&mut h, "secret-one-key")?;
    tools_and_evict()?;

    let mut h = harness_over(
        FixtureBackend::demo_dropping_after(Duration::from_secs(3600)),
        Settings::default(),
    );
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    go(&mut h, "KEDA scalers");
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    wait_for(&mut h, "the ScaledObject list", |h| has(h, "orders-worker"))?;
    let Some(row) = h.query_all_by_label("orders-worker").next_back() else {
        bail!("no orders-worker row");
    };
    row.click();
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(resume) = h.query_all_by_label_contains("Resume").find(|n| {
        n.accesskit_node()
            .label()
            .is_some_and(|l| l.ends_with("Resume"))
    }) else {
        bail!("no Resume button");
    };
    resume.click();
    h.run_steps(20);
    save(&mut h, "keda-resume")
}

/// The Toolbox, the App log and the Evict dialog with its dry run.
fn tools_and_evict() -> Result<()> {
    let mut h = harness(Settings::default());
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    go(&mut h, "Toolbox");
    wait_for(&mut h, "the panels", |h| {
        has(h, "Auth plugins your kubeconfigs use")
    })?;
    save(&mut h, "toolbox")?;
    go(&mut h, "App log");
    wait_for(&mut h, "the lines", |h| has(h, "context staging-eu opened"))?;
    save(&mut h, "app-log")?;
    go(&mut h, "Pods");
    wait_for(&mut h, "the pods", |h| {
        has(h, "checkout-api-7d9f8c6b5-2xkqp")
    })?;
    click(&mut h, "checkout-api-7d9f8c6b5-2xkqp")?;
    h.run_steps(10);
    if h.query_by_label("Evict\u{2026}").is_none() {
        click(&mut h, "More")?;
    }
    click(&mut h, "Evict\u{2026}")?;
    wait_for(&mut h, "the dry run", |h| has(h, "would be allowed"))?;
    save(&mut h, "evict-dialog")
}
