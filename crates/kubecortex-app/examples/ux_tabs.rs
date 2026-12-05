//! Renders the UX recheck's tab-bar and dock states (UXR-T1, T2, T4, K1, K2, K4, K5 and the
//! keyboard map) to PNG files for comparing with `design/mock/index.html` (`#tabs=many`,
//! `#tabs=none`, `#tabmenu=list`, `#tabmenu=ctx`, `#dockmenu=0`, `#dockclose=1`, `#dockmax=1`,
//! `#term=ended`, `#term=noshell`, `#keys=1`):
//! `cargo run -p kubecortex-app --example ux_tabs --offline`. Files go to `target/screens/uxr-<state>.png`,
//! dark theme, 1440 by 900 as the mock shots.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) with real keys
//! and clicks, and renders with `egui_kittest`'s wgpu renderer. The local terminal runs a
//! scripted `/bin/sh -c` program, never the user's own shell. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{ExecScript, FixtureBackend, LocalTerminalConfig, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::Clock;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";

struct Later;

impl Clock for Later {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_hours(48)
    }
}

const LOCAL_SCRIPT: &str = r#"
P='\033[35mstaging-eu\033[0m \033[90m~\033[0m $'
printf "$P kubectl get deploy -n payments\r\n"
printf 'NAME               READY   UP-TO-DATE   AVAILABLE   AGE\r\n'
printf 'payments-gateway   1/3     2            1           240d\r\n'
printf "$P "
sleep 3600
"#;

/// A fixture kubeconfig holding `staging-eu` and a fixture token, nothing real. The local
/// terminal copies it into its own owner-only directory; no cluster is contacted.
const FIXTURE_KUBECONFIG: &str = r"apiVersion: v1
kind: Config
current-context: staging-eu
clusters:
- name: staging-eu
  cluster:
    server: https://127.0.0.1:1
contexts:
- name: staging-eu
  context:
    cluster: staging-eu
    user: ops
users:
- name: ops
  user:
    token: fixture-token-not-real
";

fn harness(backend: FixtureBackend) -> Result<H> {
    let dir =
        std::env::temp_dir().join(format!("kubecortex-ux-tabs-example-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let kubeconfig = dir.join("kube-config");
    std::fs::write(&kubeconfig, FIXTURE_KUBECONFIG)?;
    let config = LocalTerminalConfig {
        shell: Some("/bin/sh".into()),
        shell_args: vec!["-c".into(), LOCAL_SCRIPT.into()],
        runtime_dir: Some(dir.clone()),
        user_kubeconfigs: Some(vec![kubeconfig]),
        working_dir: Some(dir),
        environment: None,
    };
    let app = App::new(Arc::new(backend), Arc::new(Later), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_local_terminal(config);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("ux-tabs-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(egui::Theme::Dark);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "staging live", |h| has(h, "Live, watching"))?;
    Ok(h)
}

fn wait_for(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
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

/// Opens a sidebar entry as a kept tab (Ctrl+click), as the mock's tabs are.
fn keep(h: &mut H, title: &str) {
    if let Some(entry) = h.get_all_by_label(title).next() {
        entry.scroll_to_me();
    }
    h.run_steps(2);
    if let Some(entry) = h.get_all_by_label(title).next() {
        entry.click_modifiers(egui::Modifiers::COMMAND);
    }
    h.run_steps(2);
}

fn type_line(h: &mut H, line: &str) {
    h.event(egui::Event::Text(line.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("uxr-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn many_tabs(h: &mut H) {
    for title in [
        "Overview",
        "Pods",
        "Deployments",
        "Nodes",
        "Events",
        "Services",
        "ConfigMaps",
        "StatefulSets",
        "DaemonSets",
        "Jobs",
        "Ingresses",
        "Secrets",
    ] {
        keep(h, title);
    }
}

/// T1, T2, T4 and the keyboard map.
fn tabs() -> Result<()> {
    let mut h = harness(FixtureBackend::demo())?;
    many_tabs(&mut h);
    save(&mut h, "tabs-many")?;
    if let Some(list) = h.query_by_label_contains("All tabs,") {
        list.click();
        h.run_steps(3);
        save(&mut h, "tabs-list")?;
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
    }
    h.get_by_label("Pods tab").click_secondary();
    h.run_steps(3);
    save(&mut h, "tabs-ctx")?;
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.key_press(egui::Key::Questionmark);
    h.run_steps(3);
    save(&mut h, "keys")?;
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    for _ in 0..40 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run_steps(1);
    }
    save(&mut h, "tabs-none")
}

/// K1, K2, K4, K5.
fn dock() -> Result<()> {
    let mut h = harness(FixtureBackend::demo())?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    save(&mut h, "dock-empty")?;
    h.get_by_label("New terminal").click();
    h.run_steps(3);
    h.get_by_label_contains("Local terminal in staging-eu")
        .click();
    wait_for(&mut h, "the local terminal", |h| {
        has(h, "payments-gateway   1/3")
    })?;
    save(&mut h, "dock-1")?;
    keep(&mut h, "Pods");
    wait_for(&mut h, "the pods", |h| has(h, POD))?;
    h.get_by_label(POD).click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_for(&mut h, "the container picker", |h| {
        has(h, "Which container")
    })?;
    h.get_by_label("Open shell in container api").click();
    wait_for(&mut h, "the prompt", |h| has(h, "/app $"))?;
    type_line(&mut h, "wget -qO- localhost:8080/healthz");
    wait_for(&mut h, "the reply", |h| has(h, "\"payments\":\"degraded\""))?;
    h.get_by_label(&format!("sh: {POD}")).click_secondary();
    h.run_steps(3);
    save(&mut h, "dock-menu")?;
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label(&format!("Close sh: {POD}")).click();
    wait_for(&mut h, "the confirmation", |h| has(h, "End and close"))?;
    save(&mut h, "dock-close-live")?;
    h.get_by_label("Keep open").click();
    h.run_steps(3);
    h.get_by_label_contains("Maximise").click();
    h.run_steps(3);
    save(&mut h, "dock-max")?;
    h.get_by_label_contains("Restore").click();
    h.run_steps(3);
    h.get_by_label(&format!("sh: {POD}")).click();
    h.run_steps(3);
    type_line(&mut h, "ls");
    wait_for(&mut h, "the end", |h| has(h, "Session ended at"))?;
    save(&mut h, "term-ended")
}

/// K3, already on main: the no-shell card.
fn no_shell() -> Result<()> {
    let script = ExecScript {
        installed_shells: Some(Vec::new()),
        ..ExecScript::default()
    };
    let mut h = harness(FixtureBackend::demo_with_exec("checkout", POD, &script))?;
    keep(&mut h, "Pods");
    wait_for(&mut h, "the pods", |h| has(h, POD))?;
    h.get_by_label(POD).click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_for(&mut h, "the container picker", |h| {
        has(h, "Which container")
    })?;
    h.get_by_label("Open shell in container api").click();
    wait_for(&mut h, "the no-shell card", |h| {
        has(h, "This container has no shell")
    })?;
    save(&mut h, "term-noshell")
}

fn main() -> Result<()> {
    tabs()?;
    dock()?;
    no_shell()
}
