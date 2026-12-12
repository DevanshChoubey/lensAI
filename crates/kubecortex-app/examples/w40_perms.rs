//! Renders the Wave 40 Permissions states to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w40_perms`. Files go to the directory in `W40_OUT`
//! (default `target/screens/`):
//!
//! - `perms-who`: Who has access for deploy-bot (`#screen=perms`).
//! - `perms-role`: the aggregated `ClusterRole` `view` pane of group payments-oncall.
//! - `perms-bind`: the binding pane of `deploy-bot-ingress`.
//! - `perms-forbid`: the binding lists refused (`&w40perm=forbid`).
//! - `perms-me`, `perms-inc`: My permissions, and with the review reported incomplete.
//! - `perms-sa`: View permissions on a `ServiceAccount`'s pane.
//! - `perms-partial`: one list unreadable (not drawn in the mock; the plan's partial state).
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
    let dir = std::env::var_os("W40_OUT")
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
                let id = egui::Id::new("w40-perms-installed");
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

fn open_perms(backend: FixtureBackend) -> Result<H> {
    let mut h = app_over(backend)?;
    go(&mut h, "Service accounts");
    wait_for(&mut h, "the list", |h| has(h, "deploy-bot"))?;
    click(&mut h, "deploy-bot")?;
    wait_for(&mut h, "the pane", |h| has(h, "View permissions"))?;
    click(&mut h, "View permissions")?;
    wait_for(&mut h, "the bindings", |h| has(h, "deploy-bot-leases"))?;
    Ok(h)
}

fn pick(h: &mut H, choice: &str) -> Result<()> {
    let Some(combo) = h.get_all_by_role(egui::accesskit::Role::ComboBox).next() else {
        bail!("no picker");
    };
    combo.click();
    h.run_steps(3);
    click(h, choice)
}

fn script_forbidden(backend: &FixtureBackend) {
    backend.script_rbac(|s| {
        s.objects = Some(kubecortex_core::QueryResult::Error(
            kubecortex_core::QueryError {
                kind: kubecortex_core::QueryErrorKind::Forbidden,
                target: kubecortex_core::Target {
                    context: ContextId("staging-eu".to_owned()),
                    namespace: None,
                    kind: "rolebindings and clusterrolebindings".to_owned(),
                    name: None,
                },
                message: "rolebindings is forbidden".to_owned(),
            },
        ));
    });
}

fn states() -> Result<()> {
    let mut h = open_perms(FixtureBackend::demo())?;
    save(&mut h, "perms-who")?;
    click(&mut h, "deploy-bot-ingress")?;
    wait_for(&mut h, "the pane", |h| has(h, "Rules of ClusterRole edit"))?;
    save(&mut h, "perms-bind")?;

    pick(&mut h, "Group payments-oncall")?;
    wait_for(&mut h, "the binding", |h| has(h, "payments-readers"))?;
    click(&mut h, "payments-readers")?;
    wait_for(&mut h, "the pane", |h| has(h, "ClusterRole view"))?;
    let Some(link) = h.get_all_by_label("ClusterRole view").last() else {
        bail!("no link");
    };
    link.click();
    h.run_steps(3);
    wait_for(&mut h, "the aggregated pane", |h| {
        has(h, "Aggregated from 3")
    })?;
    save(&mut h, "perms-role")?;

    let backend = FixtureBackend::demo();
    script_forbidden(&backend);
    let mut h = app_over(backend)?;
    go(&mut h, "Permissions");
    wait_for(&mut h, "the line", |h| has(h, "no access"))?;
    save(&mut h, "perms-forbid")?;

    let mut h = app_over(FixtureBackend::demo())?;
    go(&mut h, "Permissions");
    wait_for(&mut h, "the view", |h| has(h, "My permissions"))?;
    click(&mut h, "My permissions")?;
    wait_for(&mut h, "the review", |h| has(h, "Complete"))?;
    save(&mut h, "perms-me")?;

    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| s.review_incomplete = true);
    let mut h = app_over(backend)?;
    go(&mut h, "Permissions");
    wait_for(&mut h, "the view", |h| has(h, "My permissions"))?;
    click(&mut h, "My permissions")?;
    wait_for(&mut h, "the review", |h| has(h, "Incomplete"))?;
    save(&mut h, "perms-inc")?;

    let mut h = app_over(FixtureBackend::demo())?;
    go(&mut h, "Service accounts");
    wait_for(&mut h, "the list", |h| has(h, "deploy-bot"))?;
    click(&mut h, "deploy-bot")?;
    wait_for(&mut h, "the pane", |h| has(h, "View permissions"))?;
    save(&mut h, "perms-sa")?;

    let mut objects = FixtureBackend::demo_rbac_objects();
    objects
        .roles
        .retain(|r| r.kind != kubecortex_core::RoleKind::ClusterRole);
    objects.unread = vec![kubecortex_core::RbacKind::ClusterRoles];
    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| {
        s.objects = Some(kubecortex_core::QueryResult::Value(
            kubecortex_core::Snapshot {
                value: objects,
                freshness: kubecortex_core::Freshness::Snapshot {
                    at: kubecortex_api::fixture_epoch(),
                },
                scope: kubecortex_core::ResultScope::Partial {
                    missing: vec!["clusterroles: clusterroles is forbidden".to_owned()],
                },
            },
        ));
    });
    let mut h = open_perms(backend)?;
    wait_for(&mut h, "the line", |h| {
        has(h, "Not every list could be read")
    })?;
    save(&mut h, "perms-partial")
}

fn main() -> Result<()> {
    states()
}
