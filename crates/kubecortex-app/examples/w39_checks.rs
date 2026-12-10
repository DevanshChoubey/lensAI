//! Renders the Wave 39 screens to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w39_checks`. Files go to the directory in `W39_OUT`
//! (default `target/screens/`):
//!
//! - `gupg-135`, `gupg-136`, `gupg-137`: the Upgrade check against each offered target.
//! - `gskip-none`, `gskip-one`: Best practice before and after "Skip here" on one workload.
//! - `gpane-checkout`: the Best practice section of the Deployment `checkout-api`.
//! - `ghook-running`, `ghook-failed`, `ghook-none`: the Hooks tab of the release `ledger-sync`
//!   (running, one hook failed, a revision with no hooks).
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
use kubecortex_core::{
    Clock, ContextId, HookPhase, ReleaseHook, ReleaseHooks, ReleaseRef, Settings,
};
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
    let dir = std::env::var_os("W39_OUT")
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
                let id = egui::Id::new("w39-checks-installed");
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

fn upgrade_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo())?;
    go(&mut h, "Upgrade check");
    wait_for(&mut h, "the check", |h| has(h, "Kubelet version skew"))?;
    save(&mut h, "gupg-135")?;
    for (target, name) in [("v1.36", "gupg-136"), ("v1.37", "gupg-137")] {
        click(&mut h, &format!("Target {target}"))?;
        wait_for(&mut h, "the target", |h| {
            h.query_all_by_label_contains(&format!("move to {target}"))
                .next()
                .is_some()
                || has(h, target)
        })?;
        save(&mut h, name)?;
    }
    Ok(())
}

fn checks_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo())?;
    go(&mut h, "Best practice");
    wait_for(&mut h, "the checks", |h| has(h, "workloads checked"))?;
    save(&mut h, "gskip-none")?;
    let Some(node) = h.query_all_by_label_contains("Skip here").next() else {
        bail!("no Skip here");
    };
    node.click();
    h.run_steps(4);
    wait_for(&mut h, "the skip", |h| has(h, "skipped by you"))?;
    save(&mut h, "gskip-one")?;
    go(&mut h, "Deployments");
    wait_for(&mut h, "the rows", |h| has(h, "checkout-api"))?;
    click(&mut h, "checkout-api")?;
    wait_for(&mut h, "the pane section", |h| {
        has(h, "pass") && has(h, "Overview tab")
    })?;
    save(&mut h, "gpane-checkout")
}

fn hook_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo())?;
    go(&mut h, "Helm releases");
    wait_for(&mut h, "the releases", |h| has(h, "ledger-sync"))?;
    click(&mut h, "ledger-sync")?;
    wait_for(&mut h, "the pane", |h| has(h, "Hooks tab"))?;
    click(&mut h, "Hooks tab")?;
    wait_for(&mut h, "the hooks", |h| has(h, "is running"))?;
    save(&mut h, "ghook-running")?;
    let backend = FixtureBackend::demo();
    let failed = failed_hooks();
    backend.script_release_hooks(failed);
    let mut h = app_over(backend)?;
    go(&mut h, "Helm releases");
    wait_for(&mut h, "the releases", |h| has(h, "ledger-sync"))?;
    click(&mut h, "ledger-sync")?;
    wait_for(&mut h, "the pane", |h| has(h, "Hooks (1 failed) tab"))?;
    click(&mut h, "Hooks (1 failed) tab")?;
    wait_for(&mut h, "the failed hook", |h| has(h, "failed."))?;
    save(&mut h, "ghook-failed")
}

/// Revision 3 of `ledger-sync` with the migration Job failed (fictional).
fn failed_hooks() -> ReleaseHooks {
    let hook = |name: &str, kind: &str, weight, policy: &str, phase: HookPhase| {
        let started_at = (phase != HookPhase::NotRun).then(kubecortex_api::fixture_epoch);
        ReleaseHook {
            name: name.to_owned(),
            kind: kind.to_owned(),
            path: format!("ledger-sync/templates/{name}.yaml"),
            events: vec!["post-upgrade".to_owned()],
            weight,
            delete_policies: vec![policy.to_owned()],
            phase,
            started_at,
            completed_at: None,
        }
    };
    ReleaseHooks {
        release: ReleaseRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: "ledger-sync".to_owned(),
            name: "ledger-sync".to_owned(),
        },
        revision: 3,
        hooks: vec![
            hook(
                "ledger-migrate",
                "Job",
                -5,
                "before-hook-creation",
                HookPhase::Failed,
            ),
            hook(
                "ledger-smoke-test",
                "Pod",
                5,
                "hook-succeeded",
                HookPhase::NotRun,
            ),
        ],
    }
}

fn main() -> Result<()> {
    upgrade_states()?;
    checks_states()?;
    hook_states()
}
