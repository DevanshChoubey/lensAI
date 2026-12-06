//! Renders the Secrets screen and its reveal to PNG files for comparing with
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example secrets`. Files go to
//! `target/screens/` (`secrets-list.png`, `secrets-detail.png`, `secrets-confirm.png`,
//! `secrets-revealed.png`, `secrets-hidden-again.png`, `secrets-forbidden.png`,
//! `secrets-dark.png`). The values are fictional strings the scripted scenario returns.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) and renders
//! with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a software one such as
//! lavapipe); no test and no gate uses it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, RevealBehavior, Scenario, Step, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{
    Clock, ContextId, ContextInfo, QueryErrorKind, ResultScope, SecretKey, SecretRow,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

/// A clock the example moves by hand.
struct Clock0(AtomicU64);

impl Clock for Clock0 {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

fn info(name: &str) -> ContextInfo {
    ContextInfo {
        id: ContextId(name.to_owned()),
        cluster: name.to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/config".into(),
        is_current: false,
    }
}

/// A key's size is `name.len() * 9` bytes, as in the mock.
fn key(name: &str) -> SecretKey {
    SecretKey {
        name: name.to_owned(),
        bytes: u64::try_from(name.len() * 9).unwrap_or(u64::MAX),
    }
}

fn rows() -> Vec<SecretRow> {
    let row = |name: &str, ns: &str, type_: &str, keys: &[&str], days: u64| SecretRow {
        name: name.to_owned(),
        namespace: ns.to_owned(),
        type_: type_.to_owned(),
        keys: keys.iter().map(|k| key(k)).collect(),
        created: fixture_epoch().checked_sub(Duration::from_hours(24 * days)),
    };
    vec![
        row(
            "payments-gateway-db",
            "payments",
            "Opaque",
            &["host", "user", "password"],
            240,
        ),
        row(
            "checkout-api-tls",
            "checkout",
            "kubernetes.io/tls",
            &["tls.crt", "tls.key"],
            60,
        ),
        row(
            "registry-pull",
            "checkout",
            "kubernetes.io/dockerconfigjson",
            &[".dockerconfigjson"],
            300,
        ),
    ]
}

/// `lab` (Alt+1) is ordinary, `prod` (Alt+2) is protected, `locked` (Alt+3) may not list secrets.
fn backend() -> FixtureBackend {
    let values = BTreeMap::from([(
        (
            "payments".to_owned(),
            "payments-gateway-db".to_owned(),
            "password".to_owned(),
        ),
        b"fictional-pw-9Zq4-not-real".to_vec(),
    )]);
    let ok = |name: &str| {
        (
            info(name),
            Scenario {
                secrets: vec![Step::Rows(rows(), ResultScope::Complete)],
                reveal: RevealBehavior::Allow,
                secret_values: values.clone(),
                ..Scenario::default()
            },
        )
    };
    let locked = Scenario {
        secrets: vec![Step::Failed(
            QueryErrorKind::Forbidden,
            "secrets is forbidden".to_owned(),
        )],
        ..Scenario::default()
    };
    FixtureBackend::new(vec![ok("lab"), ok("prod"), (info("locked"), locked)])
}

fn harness(dark: bool) -> (H, Arc<Clock0>) {
    let clock = Arc::new(Clock0(AtomicU64::new(0)));
    let app = App::new(Arc::new(backend()), clock.clone(), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_protected([ContextId("prod".to_owned())]);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("secrets-example-installed");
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
    (h, clock)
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

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens the context on Alt+`key`, then Secrets from the sidebar (which scrolls).
fn open(h: &mut H, key: egui::Key) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the sidebar", |h| has(h, "Secrets"))?;
    if let Some(entry) = h.get_all_by_label("Secrets").next() {
        entry.scroll_to_me();
    }
    h.run_steps(3);
    if let Some(entry) = h.get_all_by_label("Secrets").next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
}

/// Selects the payments secret and opens its panel.
fn open_detail(h: &mut H) -> Result<()> {
    wait_for(h, "the list", |h| has(h, "Live, watching 3 secrets"))?;
    h.get_by_label("payments-gateway-db").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(h, "the detail", |h| has(h, "Close details"))
}

/// Presses Reveal on `password`, which opens the confirmation once it has its plan.
fn press_reveal(h: &mut H) -> Result<()> {
    h.get_by_label("Reveal key password").click();
    wait_for(h, "the plan", |h| {
        has(h, "Switching context or namespace") && has(h, "get secrets")
    })?;
    h.run_steps(8);
    Ok(())
}

fn confirm(h: &mut H) -> Result<()> {
    h.get_by_label("Reveal secret value").click();
    wait_for(h, "the value", |h| has(h, "fictional-pw-9Zq4-not-real"))
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn main() -> Result<()> {
    let (mut h, _) = harness(false);
    open(&mut h, egui::Key::Num1)?;
    wait_for(&mut h, "the list", |h| has(h, "Live, watching 3 secrets"))?;
    save(&mut h, "secrets-list")?;
    open_detail(&mut h)?;
    save(&mut h, "secrets-detail")?;

    // The protected context: the dialog asks for the secret's name.
    let (mut h, clock) = harness(false);
    open(&mut h, egui::Key::Num2)?;
    open_detail(&mut h)?;
    press_reveal(&mut h)?;
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .last()
        .context("the typed-name field")?
        .type_text("payments-gateway-db");
    h.run_steps(4);
    save(&mut h, "secrets-confirm")?;
    confirm(&mut h)?;
    save(&mut h, "secrets-revealed")?;
    clock.0.fetch_add(60, Ordering::SeqCst);
    wait_for(&mut h, "the value to go", |h| has(h, "Hidden again."))?;
    save(&mut h, "secrets-hidden-again")?;

    let (mut h, _) = harness(false);
    open(&mut h, egui::Key::Num3)?;
    wait_for(&mut h, "the refusal", |h| {
        has(h, "You cannot list secrets here")
    })?;
    save(&mut h, "secrets-forbidden")?;

    let (mut h, _) = harness(true);
    open(&mut h, egui::Key::Num1)?;
    open_detail(&mut h)?;
    save(&mut h, "secrets-dark")
}
