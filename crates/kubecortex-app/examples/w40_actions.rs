//! Renders the Wave 40 workload actions to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w40_actions`. Files go to the directory in `W40_OUT`
//! (default `target/screens/`):
//!
//! - `cj-pane`: the `CronJob` pane of `ledger-export` with Trigger now and Suspend.
//! - `cj-trigger`, `cj-trigger-refused`: Trigger now (Helm-owned), and its dry run refused by a
//!   quota.
//! - `cj-suspend`, `cj-suspend-refused`, `cj-resume`: Suspend (Helm-owned), refused by RBAC, and
//!   Resume of the suspended, Flux-owned `cart-cleanup`.
//! - `set-image-form`: the Set image form of `checkout-api`.
//! - `set-image-flux`, `set-image-argo-helm`, `set-image-helm`, `set-image-sts`: the confirmation
//!   for `checkout-api` (Flux), `payments-gateway` (Argo CD and Helm), `edge-proxy` (Helm) and
//!   the `StatefulSet` `fraud-score` (no owner).
//! - `set-image-refused`: Set image refused by an admission webhook.
//! - `prod-cj-pane`, `prod-cj-trigger`, `prod-cj-suspend`, `prod-set-image`: the protected context
//!   `prod-payments`: Trigger now not offered, and Suspend and Set image as pull request drafts.
//!
//! Headless over `FixtureBackend` (fictional data). Nothing is sent anywhere. Rendered with
//! `egui_kittest`'s wgpu renderer; it needs a wgpu adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{ActionBehavior, FixtureBackend, SettingsStore};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Clock, ContextId, QueryErrorKind, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        // 14:07 UTC on the fixture day, the time the mock's Job name carries (`-manual-1407`).
        kubecortex_api::fixture_epoch() + Duration::from_mins(6 * 60 + 7)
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

/// Clicks the last button labelled `label` below the title bar (a dialog's button comes after
/// the pane's of the same name).
fn press(h: &mut H, label: &str) -> Result<()> {
    h.run_steps(4);
    let Some(node) = h
        .get_all_by_role_and_label(egui::accesskit::Role::Button, label)
        .rfind(|b| b.rect().top() > 48.0)
    else {
        bail!("no button labelled {label}");
    };
    node.click();
    h.run_steps(4);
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

fn open_row(h: &mut H, screen: &str, name: &str) -> Result<()> {
    go(h, screen);
    wait_for(h, name, |h| has(h, name))?;
    let Some(row) = h.get_all_by_label(name).next() else {
        bail!("no row {name}");
    };
    row.click();
    wait_for(h, "the pane", |h| {
        has(h, "Close details") || has(h, "Close deployment")
    })
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(8);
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

/// The app over `backend`, on the context bound to `alt` (2 staging-eu, 3 prod-payments).
fn app_over(backend: FixtureBackend, alt: egui::Key) -> Result<H> {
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
    .with_zone(ClockZone::Utc)
    .with_protected([ContextId("prod-payments".to_owned())]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w40-actions-installed");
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
    h.key_press_modifiers(egui::Modifiers::ALT, alt);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching") || has(h, "Partial")
    })?;
    Ok(h)
}

fn refusing(message: &str) -> FixtureBackend {
    let message = message.to_owned();
    FixtureBackend::demo_with(move |s| {
        s.actions = ActionBehavior::Reject(QueryErrorKind::Forbidden, message.clone());
    })
}

fn cronjob_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo(), egui::Key::Num2)?;
    open_row(&mut h, "CronJobs", "ledger-export")?;
    save(&mut h, "cj-pane")?;
    press(&mut h, "Trigger now")?;
    wait_for(&mut h, "the dry run", |h| has(h, "Dry run: accepted."))?;
    save(&mut h, "cj-trigger")?;
    h.key_press(egui::Key::Escape);
    press(&mut h, "Suspend")?;
    wait_for(&mut h, "the dry run", |h| has(h, "Dry run: accepted."))?;
    save(&mut h, "cj-suspend")?;
    h.key_press(egui::Key::Escape);
    open_row(&mut h, "CronJobs", "cart-cleanup")?;
    press(&mut h, "Resume")?;
    wait_for(&mut h, "the dry run", |h| has(h, "Dry run: accepted."))?;
    save(&mut h, "cj-resume")
}

fn refused_states() -> Result<()> {
    let quota = "jobs.batch \"ledger-export-manual-1407\" is forbidden: exceeded quota: \
                 ledger-sync-quota, requested: count/jobs.batch=1, used: count/jobs.batch=20, \
                 limited: count/jobs.batch=20";
    let mut h = app_over(refusing(quota), egui::Key::Num2)?;
    open_row(&mut h, "CronJobs", "ledger-export")?;
    press(&mut h, "Trigger now")?;
    wait_for(&mut h, "the refusal", |h| has(h, "exceeded quota"))?;
    save(&mut h, "cj-trigger-refused")?;
    let rbac = "cronjobs.batch \"ledger-export\" is forbidden: User \"dev@example.com\" cannot \
                patch resource \"cronjobs\" in API group \"batch\" in the namespace \"ledger-sync\"";
    let mut h = app_over(refusing(rbac), egui::Key::Num2)?;
    open_row(&mut h, "CronJobs", "ledger-export")?;
    press(&mut h, "Suspend")?;
    wait_for(&mut h, "the refusal", |h| has(h, "cannot patch"))?;
    save(&mut h, "cj-suspend-refused")?;
    let webhook = "admission webhook \"images.policy.example.com\" denied the request: images \
                   must come from registry.example.com/approved/";
    let mut h = app_over(refusing(webhook), egui::Key::Num2)?;
    set_image(&mut h, "Deployments", "checkout-api", "checkout-api:4.12.1")?;
    wait_for(&mut h, "the refusal", |h| has(h, "denied the request"))?;
    save(&mut h, "set-image-refused")
}

/// Opens Set image on `name`, types `tag` into the first container's field and presses Next.
fn set_image(h: &mut H, screen: &str, name: &str, tag: &str) -> Result<()> {
    open_row(h, screen, name)?;
    press(h, "Set image\u{2026}")?;
    wait_for(h, "the form", |h| has(h, "now registry.example.com/"))?;
    let field = || "the image field";
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .context(field())?
        .focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .context(field())?
        .type_text(&format!("registry.example.com/{tag}"));
    h.run_steps(2);
    press(h, "Next")
}

fn set_image_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo(), egui::Key::Num2)?;
    open_row(&mut h, "Deployments", "checkout-api")?;
    press(&mut h, "Set image\u{2026}")?;
    wait_for(&mut h, "the form", |h| has(h, "now registry.example.com/"))?;
    save(&mut h, "set-image-form")?;
    h.key_press(egui::Key::Escape);
    let cases = [
        (
            "Deployments",
            "checkout-api",
            "checkout-api:4.12.1",
            "set-image-flux",
        ),
        (
            "Deployments",
            "payments-gateway",
            "payments-gateway:7.0.1",
            "set-image-argo-helm",
        ),
        (
            "Deployments",
            "edge-proxy",
            "edge-proxy:1.27.4",
            "set-image-helm",
        ),
        (
            "StatefulSets",
            "fraud-score",
            "fraud-score:1.0.1",
            "set-image-sts",
        ),
    ];
    for (screen, name, tag, file) in cases {
        let mut h = app_over(FixtureBackend::demo(), egui::Key::Num2)?;
        set_image(&mut h, screen, name, tag)?;
        wait_for(&mut h, "the dry run", |h| has(h, "Dry run: accepted."))?;
        save(&mut h, file)?;
    }
    Ok(())
}

fn production_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo(), egui::Key::Num3)?;
    open_row(&mut h, "CronJobs", "ledger-export")?;
    save(&mut h, "prod-cj-pane")?;
    press(&mut h, "Trigger now")?;
    wait_for(&mut h, "the reason", |h| has(h, "is not offered there"))?;
    save(&mut h, "prod-cj-trigger")?;
    h.key_press(egui::Key::Escape);
    press(&mut h, "Suspend")?;
    wait_for(&mut h, "the draft", |h| has(h, "Goes to Git through"))?;
    save(&mut h, "prod-cj-suspend")?;
    let mut h = app_over(FixtureBackend::demo(), egui::Key::Num3)?;
    set_image(
        &mut h,
        "Deployments",
        "payments-gateway",
        "payments-gateway:7.0.1",
    )?;
    wait_for(&mut h, "the draft", |h| has(h, "Goes to Git through"))?;
    save(&mut h, "prod-set-image")
}

fn main() -> Result<()> {
    cronjob_states()?;
    refused_states()?;
    set_image_states()?;
    production_states()
}
