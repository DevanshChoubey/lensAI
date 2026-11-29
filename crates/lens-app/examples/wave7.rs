//! Renders the Wave 7 placeholders (the assistant panel, Settings, the lock) to PNG files:
//! `cargo run -p lens-app --example wave7`. Files go to `target/screens/`.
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
use lens_api::{
    AssistantParts, FixtureAuthenticator, FixtureHandle, FixtureScript, FixtureSignIn, KeyVault,
    SettingsStore,
};
use lens_api::{FixtureBackend, fixture_epoch};
use lens_app::app::{App, Services};
use lens_app::shell::ClockZone;
use lens_core::Clock;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(services: Services, dark: bool) -> H {
    let app = App::with_services(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1))),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 1500.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("screens-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    lens_app::theme::install(ui.ctx());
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

/// Opens the context on Alt+`key`, then `screen` from the sidebar.
fn open(h: &mut H, key: egui::Key, screen: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the namespaces answer", |h| {
        has(h, "Live, watching") || has(h, "Signed out.")
    })?;
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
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

fn ready_services(handle: &FixtureHandle) -> Services {
    let mut settings = lens_core::Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    settings.assistant.provider = Some(lens_core::ProviderKind::Compatible);
    settings.assistant.endpoint = Some("http://127.0.0.1:11434/v1".to_owned());
    settings.assistant.model = Some("example-large".to_owned());
    Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([
            FixtureSignIn::Cancel,
            FixtureSignIn::Accept,
        ]))),
        assistant: Some(AssistantParts::from_fixture(handle)),
        vault: Some(KeyVault::memory()),
    }
}

fn ctrl(h: &mut H, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(3);
}

/// Types `question` into the panel's composer and presses Enter.
fn ask(h: &mut H, question: &str) -> Result<()> {
    {
        let input = h
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .next()
            .or_else(|| h.get_all_by_role(egui::accesskit::Role::TextInput).next())
            .context("the composer")?;
        input.click();
    }
    h.run_steps(2);
    h.event(egui::Event::Text(question.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    Ok(())
}

/// One live conversation against the fixture assistant scripted as `script`: the panel as it is
/// once `marker` is on screen, saved as `wave7-panel-<name>`.
fn live(script: FixtureScript, name: &str, marker: &str) -> Result<()> {
    let handle = FixtureHandle::new(script);
    let mut h = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Why is payments-gateway failing?")?;
    wait_for(&mut h, marker, |h| has(h, marker))?;
    save(&mut h, &format!("wave7-panel-{name}"))
}

/// "reading", then Stop, then "stopped".
fn reading_and_stopped() -> Result<()> {
    let handle = FixtureHandle::new(FixtureScript::Reading);
    let mut h = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Is anything wrong in the checkout namespace?")?;
    wait_for(&mut h, "Stop", |h| has(h, "Stops the reads"))?;
    save(&mut h, "wave7-panel-reading")?;
    if let Some(stop) = h
        .get_all_by_label_contains("Stop")
        .find(|n| n.rect().width() < 120.0)
    {
        stop.click();
    }
    wait_for(&mut h, "stopped", |h| has(h, "Ask again"))?;
    save(&mut h, "wave7-panel-stopped")
}

/// The proposal's own confirmation, opened from "Review and confirm".
fn review() -> Result<()> {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let mut h = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Why is payments-gateway failing?")?;
    wait_for(&mut h, "the proposal", |h| has(h, "Review and confirm"))?;
    if let Some(button) = h.get_all_by_label("Review and confirm").next() {
        button.click();
    }
    wait_for(&mut h, "the dialog", |h| {
        has(h, "Proposed by the assistant")
    })?;
    save(&mut h, "wave7-proposal-confirm")
}

fn main() -> Result<()> {
    live(
        FixtureScript::AnswerAndProposal,
        "live-answer",
        "Review and confirm",
    )?;
    live(FixtureScript::CutOff, "live-cutoff", "Ask it to continue")?;
    live(
        FixtureScript::Stale,
        "live-stale",
        "Part of this answer is stale",
    )?;
    live(
        FixtureScript::SecretRequest,
        "live-secret",
        "Open the Secret",
    )?;
    live(
        FixtureScript::KeyRejected,
        "live-keybad",
        "The provider rejected the key",
    )?;
    live(
        FixtureScript::Unreachable,
        "live-unreachable",
        "Could not reach",
    )?;
    live(
        FixtureScript::RateLimited,
        "live-ratelimit",
        "rate limiting this key",
    )?;
    reading_and_stopped()?;
    review()?;
    // No provider yet: the panel says what is still needed; Settings has no lock.
    let mut h = harness(Services::default(), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    save(&mut h, "wave7-panel-setup")?;
    ctrl(&mut h, egui::Key::Comma);
    save(&mut h, "wave7-settings-appearance-first")?;
    for pane in ["Assistant", "Security", "Appearance", "Audit"] {
        // The settings list sits right of the rail and left of the panel (the rail also has an
        // "Assistant" entry).
        let entry = h
            .get_all_by_label(pane)
            .find(|n| n.rect().min.x > 300.0 && n.rect().min.x < 500.0);
        if let Some(entry) = entry {
            entry.click();
        }
        h.run_steps(3);
        save(
            &mut h,
            &format!("wave7-settings-{}", pane.to_lowercase().replace(' ', "-")),
        )?;
    }

    // Ready: Ask why on the crash notice, then the answer and its proposal.
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let mut h = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    save(&mut h, "wave7-panel-ready")?;
    wait_for(&mut h, "the pod row", |h| {
        has(h, "payments-gateway-66b4d7c8f-lm5sd")
    })?;
    if let Some(row) = h
        .get_all_by_label_contains("payments-gateway-66b4d7c8f-lm5sd")
        .next()
    {
        row.click();
    }
    h.key_press(egui::Key::Enter);
    wait_for(&mut h, "the crash notice", |h| {
        h.query_all_by_label("Ask why").next().is_some()
    })?;
    save(&mut h, "wave7-ask-why-button")?;
    if let Some(button) = h.get_all_by_label("Ask why").next() {
        button.click();
    }
    wait_for(&mut h, "the proposal", |h| has(h, "Review and confirm"))?;
    save(&mut h, "wave7-panel-answer")?;

    // The lock, locked by hand.
    ctrl(&mut h, egui::Key::L);
    save(&mut h, "wave7-lock")?;
    Ok(())
}
