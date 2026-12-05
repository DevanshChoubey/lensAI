//! Renders the terminal dock and the Terminals screen to PNG files for comparing with
//! `design/mock/index.html` (`#screen=terminals&term=leftover`, the dock's three tabs):
//! `cargo run -p kubecortex-app --example terminals --features demo`. Files go to
//! `target/screens/terminals-<state>[-dark].png`.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) with real keys
//! and clicks, and renders with `egui_kittest`'s wgpu renderer, so it needs a wgpu adapter. The
//! local terminal runs a scripted `/bin/sh -c` program, never the user's own shell. No test and
//! no gate uses it.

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
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

/// Two days after the fixtures' epoch, so the leftover pod (created at the epoch) reads "2d".
struct TwoDaysLater;

impl Clock for TwoDaysLater {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_hours(48)
    }
}

/// The mock's local tab: `kubectl get deploy` and `rollout history`, with the prompt in the
/// accent colour (SGR 35) and the path muted (SGR 90).
const LOCAL_SCRIPT: &str = r#"
P='\033[35mstaging-eu\033[0m \033[90m~\033[0m $'
printf "$P kubectl get deploy -n payments\r\n"
printf 'NAME               READY   UP-TO-DATE   AVAILABLE   AGE\r\n'
printf 'payments-gateway   1/3     2            1           240d\r\n'
printf 'fraud-score        1/2     2            1           12d\r\n'
printf "$P kubectl rollout history deploy/payments-gateway -n payments\r\n"
printf 'REVISION  CHANGE-CAUSE\r\n'
printf '14        chart payments-gateway-6.4.2\r\n'
printf '15        chart payments-gateway-7.0.0\r\n'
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

fn local_config(dir: PathBuf) -> Result<LocalTerminalConfig> {
    let kubeconfig = dir.join("kube-config");
    std::fs::write(&kubeconfig, FIXTURE_KUBECONFIG)?;
    Ok(LocalTerminalConfig {
        shell: Some("/bin/sh".into()),
        shell_args: vec!["-c".into(), LOCAL_SCRIPT.into()],
        runtime_dir: Some(dir.clone()),
        user_kubeconfigs: Some(vec![kubeconfig]),
        working_dir: Some(dir),
        environment: None,
    })
}

fn harness(dark: bool) -> Result<H> {
    harness_over(dark, FixtureBackend::demo())
}

fn harness_over(dark: bool, backend: FixtureBackend) -> Result<H> {
    let dir = std::env::temp_dir().join(format!("lens-terminals-example-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let app = App::new(Arc::new(backend), Arc::new(TwoDaysLater), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_local_terminal(local_config(dir)?);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("terminals-example-installed");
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

fn go(h: &mut H, title: &str) {
    if let Some(entry) = h.get_all_by_label(title).next() {
        entry.scroll_to_me();
    }
    h.run_steps(3);
    if let Some(entry) = h.get_all_by_label(title).next() {
        entry.click();
    }
    h.run_steps(2);
}

fn type_line(h: &mut H, line: &str) {
    h.event(egui::Event::Text(line.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
}

fn save(h: &mut H, name: &str, dark: bool) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let suffix = if dark { "-dark" } else { "" };
    let path = dir.join(format!("terminals-{name}{suffix}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn open_staging(h: &mut H) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))
}

/// Shell in the checkout pod: `S` on the selected row, then the container picker.
fn open_exec(h: &mut H) -> Result<()> {
    go(h, "Pods");
    wait_for(h, "the pods", |h| has(h, "checkout-api-7d9f8c6b5-2xkqp"))?;
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_for(h, "the container picker", |h| has(h, "Which container"))?;
    save_picker(h)?;
    h.get_by_label("Open shell in container api").click();
    wait_for(h, "the shell prompt", |h| has(h, "/app $"))?;
    type_line(h, "wget -qO- localhost:8080/healthz");
    wait_for(h, "the reply", |h| has(h, "\"payments\":\"degraded\""))
}

fn save_picker(h: &mut H) -> Result<()> {
    h.run_steps(3);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    image.save(dir.join("terminals-picker.png"))?;
    Ok(())
}

fn run(dark: bool) -> Result<()> {
    let mut h = harness(dark)?;
    open_staging(&mut h)?;
    open_exec(&mut h)?;
    save(&mut h, "exec", dark)?;

    // The scripted pod ends the session after its second command.
    type_line(&mut h, "ls");
    wait_for(&mut h, "the end of the session", |h| {
        has(h, "Session ended at")
    })?;
    save(&mut h, "ended", dark)?;

    // A local terminal from the "+" menu, running the scripted program.
    h.get_by_label("New terminal").click();
    h.run_steps(3);
    h.get_by_label_contains("Local terminal in staging-eu")
        .click();
    wait_for(&mut h, "the local terminal", |h| {
        has(h, "payments-gateway   1/3")
    })?;
    save(&mut h, "local", dark)?;

    // The Terminals screen with the leftover notice, and its delete confirmation.
    go(&mut h, "Terminals");
    wait_for(&mut h, "the leftover notice", |h| {
        has(h, "A node-shell pod was left")
    })?;
    save(&mut h, "screen", dark)?;
    h.get_by_label_contains("Delete pod lens-node-shell-ip-10-4-2-57")
        .click();
    wait_for(&mut h, "the delete confirmation", |h| has(h, "Dry run"))?;
    save(&mut h, "delete-confirm", dark)?;
    drop(h);

    // The node shell's confirmation, from the node's detail panel.
    let mut h = harness(dark)?;
    open_staging(&mut h)?;
    go(&mut h, "Nodes");
    wait_for(&mut h, "the nodes", |h| {
        has(h, "ip-10-4-3-08.example.internal")
    })?;
    h.get_by_label("ip-10-4-3-08.example.internal").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Node shell").click();
    wait_for(&mut h, "the node shell confirmation", |h| {
        has(h, "Open node shell")
    })?;
    save(&mut h, "nodeshell-confirm", dark)?;
    drop(h);

    // A container with none of the shells the engine tries (mock: `#term=noshell`).
    let script = ExecScript {
        installed_shells: Some(Vec::new()),
        ..ExecScript::default()
    };
    let backend =
        FixtureBackend::demo_with_exec("checkout", "checkout-api-7d9f8c6b5-2xkqp", &script);
    let mut h = harness_over(dark, backend)?;
    open_staging(&mut h)?;
    go(&mut h, "Pods");
    wait_for(&mut h, "the pods", |h| {
        has(h, "checkout-api-7d9f8c6b5-2xkqp")
    })?;
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_for(&mut h, "the container picker", |h| {
        has(h, "Which container")
    })?;
    h.get_by_label("Open shell in container api").click();
    wait_for(&mut h, "the no-shell card", |h| {
        has(h, "This container has no shell")
    })?;
    save(&mut h, "noshell", dark)
}

fn main() -> Result<()> {
    run(false)?;
    run(true)
}
