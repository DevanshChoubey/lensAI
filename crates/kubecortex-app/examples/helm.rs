//! Renders the Helm releases screen and its dialogs to PNG files for comparing with
//! `design/mock/index.html` (`SCREENS.helm`, `CONFIRMS.rollback`, `CONFIRMS.uninstall`):
//! `cargo run -p kubecortex-app --example helm`. Files go to `target/screens/helm-*.png` under the crate directory (`crates/kubecortex-app/`).
//!
//! It drives the app headlessly over `FixtureBackend::demo_with_helm` (fictional data, no
//! cluster) and renders with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a
//! software one such as lavapipe); no test and no gate uses it. It never sends input to a real
//! window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};
use kubecortex_api::{
    FixtureBackend, HelmAvailability, HelmRun, HelmScenario, MOCK_HELM_WEBHOOK_ERROR, fixture_epoch,
};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, ContextId};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(scenario: &HelmScenario, dark: bool, protected: bool) -> H {
    let mut app = App::new(
        Arc::new(FixtureBackend::demo_with_helm(scenario)),
        Arc::new(FixedClock),
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([ContextId("staging-eu".to_owned())]);
    }
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("helm-example-installed");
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

fn wait_text(h: &mut H, text: &str) -> Result<()> {
    wait_for(h, text, |h| has(h, text))
}

/// Clicks the first control whose label contains `text`, once it is enabled.
fn click(h: &mut H, text: &str) -> Result<()> {
    wait_for(h, text, |h| {
        h.query_all_by_label_contains(text)
            .next()
            .is_some_and(|n| !n.accesskit_node().is_disabled())
    })?;
    if let Some(node) = h.query_all_by_label_contains(text).next() {
        node.click();
    }
    h.run_steps(3);
    Ok(())
}

/// Clicks the control labelled exactly `text` (a dialog's button, not its title).
fn click_exact(h: &mut H, text: &str) -> Result<()> {
    wait_for(h, text, |h| {
        h.get_all_by_label(text)
            .next()
            .is_some_and(|n| !n.accesskit_node().is_disabled())
    })?;
    if let Some(node) = h.get_all_by_label(text).next() {
        node.click();
    }
    h.run_steps(3);
    Ok(())
}

/// Opens staging-eu, then the Helm releases screen (the `H` key), and waits for the list.
fn open(h: &mut H) -> Result<()> {
    wait_text(h, "Pick a context")?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_text(h, "Live, watching")?;
    h.key_press(egui::Key::H);
    wait_text(h, "Helm storage has no watch")?;
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("helm-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

/// A harness on the Helm screen with payments-gateway selected.
fn selected(scenario: &HelmScenario, dark: bool, protected: bool) -> Result<H> {
    let mut h = harness(scenario, dark, protected);
    open(&mut h)?;
    wait_text(&mut h, "payments-gateway")?;
    // The list is sorted by namespace and name, so the panel opens on edge-proxy: click the row.
    if let Some(node) = h.get_all_by_label("payments-gateway").next() {
        node.click();
    }
    wait_text(&mut h, "Diff 14 to 15 tab")?;
    Ok(h)
}

fn reveal(h: &mut H) -> Result<()> {
    click(h, "Values")?;
    click(h, "Reveal values")?;
    click_exact(h, "Reveal release values")?;
    wait_text(h, "fictional-pw-not-real-7Qx")
}

fn states(light: &HelmScenario) -> Result<()> {
    let mut h = selected(light, false, false)?;
    save(&mut h, "ok")?;
    click(&mut h, "Values")?;
    save(&mut h, "values-hidden")?;
    click(&mut h, "History")?;
    save(&mut h, "history")?;
    click(&mut h, "Notes")?;
    save(&mut h, "notes")?;

    let mut h = selected(light, false, false)?;
    reveal(&mut h)?;
    save(&mut h, "revealed")?;

    let mut h = selected(light, true, false)?;
    save(&mut h, "ok-dark")?;
    Ok(())
}

fn pending_and_unreadable() -> Result<()> {
    let mut h = harness(&HelmScenario::mock(), false, false);
    open(&mut h)?;
    wait_text(&mut h, "ledger-sync")?;
    if let Some(node) = h.get_all_by_label("ledger-sync").next() {
        node.click();
    }
    wait_text(&mut h, "ledger-sync is pending-upgrade")?;
    save(&mut h, "pending")?;

    let mut h = selected(&HelmScenario::mock().with_unreadable(), false, false)?;
    wait_text(&mut h, "1 release could not be read")?;
    save(&mut h, "unreadable")?;
    Ok(())
}

fn no_helm() -> Result<()> {
    let scenario = HelmScenario {
        helm: HelmAvailability::Missing("Install Helm 3 and put it on PATH.".to_owned()),
        ..HelmScenario::mock()
    };
    let mut h = selected(&scenario, false, false)?;
    wait_text(&mut h, "Check again")?;
    save(&mut h, "nohelm")
}

fn dialogs() -> Result<()> {
    let mut h = selected(&HelmScenario::mock(), false, true)?;
    click(&mut h, "Roll back to 14")?;
    wait_text(&mut h, "Bound to revision 15.")?;
    save(&mut h, "rollback-dialog")?;

    let mut h = selected(&HelmScenario::mock(), false, true)?;
    click(&mut h, "Uninstall")?;
    wait_text(&mut h, "Uninstall release?")?;
    wait_text(&mut h, "to confirm.")?;
    save(&mut h, "uninstall-dialog")?;

    let refused = HelmScenario {
        run: HelmRun::DryRunRefused(
            "Error: UPGRADE FAILED: no revision for release payments-gateway to roll back to"
                .to_owned(),
        ),
        ..HelmScenario::mock()
    };
    let mut h = selected(&refused, false, false)?;
    click(&mut h, "Roll back to 14")?;
    wait_text(&mut h, "Error: UPGRADE FAILED")?;
    save(&mut h, "dryfail")
}

fn confirm_rollback(h: &mut H) -> Result<()> {
    click(h, "Roll back to 14")?;
    wait_text(h, "Bound to revision 15.")?;
    click_exact(h, "Roll back release")
}

fn outcomes() -> Result<()> {
    let moved = HelmScenario {
        move_on_prepare: true,
        ..HelmScenario::mock()
    };
    let mut h = selected(&moved, false, false)?;
    confirm_rollback(&mut h)?;
    wait_text(&mut h, "Nothing was changed")?;
    save(&mut h, "moved")?;

    let failed = HelmScenario {
        run: HelmRun::Fail(MOCK_HELM_WEBHOOK_ERROR.to_owned()),
        ..HelmScenario::mock()
    };
    let mut h = selected(&failed, false, false)?;
    confirm_rollback(&mut h)?;
    wait_text(&mut h, "Helm failed on payments-gateway")?;
    save(&mut h, "failed")?;

    let mut h = selected(&HelmScenario::mock(), false, false)?;
    confirm_rollback(&mut h)?;
    wait_text(&mut h, "Rolled back payments-gateway")?;
    save(&mut h, "done")
}

fn list_states() -> Result<()> {
    let forbidden = HelmScenario {
        secrets_forbidden: Some(
            "secrets is forbidden: User \"demo\" cannot list resource \"secrets\"".to_owned(),
        ),
        ..HelmScenario::mock()
    };
    let mut h = harness(&forbidden, false, false);
    open(&mut h)?;
    wait_text(&mut h, "You cannot read Helm releases here")?;
    save(&mut h, "forbidden")?;

    let partial = HelmScenario {
        forbidden_namespaces: vec!["ingress".to_owned(), "kube-system".to_owned()],
        ..HelmScenario::mock()
    };
    let mut h = harness(&partial, false, false);
    open(&mut h)?;
    wait_text(&mut h, "Partial list")?;
    save(&mut h, "partial")?;

    let empty = HelmScenario {
        releases: Vec::new(),
        ..HelmScenario::mock()
    };
    let mut h = harness(&empty, false, false);
    open(&mut h)?;
    wait_text(&mut h, "No Helm releases in")?;
    save(&mut h, "empty")
}

fn main() -> Result<()> {
    states(&HelmScenario::mock())?;
    pending_and_unreadable()?;
    no_helm()?;
    dialogs()?;
    outcomes()?;
    list_states()
}
